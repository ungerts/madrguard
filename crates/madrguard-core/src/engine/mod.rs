//! The lint engine: runs the configured rules over a workspace.
//!
//! The engine knows nothing about individual rules. It selects rules from
//! the registry according to the configuration, runs document rules for
//! every analyzable target whose format they support, runs workspace rules
//! once, and converts findings into deterministic, ordered diagnostics.

use crate::config::{Config, ConfigError, Matchers, resolve_rules};
use crate::diagnostics::{
    Diagnostic, Location, OperationalFailure, RelatedLocation, Report, Severity, SkippedCheck,
};
use crate::formats::{InputFormat, ParsedDocument, UnsupportedFormat};
use crate::resources::{Requirements, ResourceResults};
use crate::rules::{
    Check, DocumentContext, Finding, Formats, Needs, Rule, Sink, Skip, Suggestions,
    WorkspaceContext,
};
use crate::source::{RelPath, SourceDocument, Span};
use crate::workspace::{DocumentRef, Workspace};

/// The result of an analysis: the report, and whether anything was judged.
///
/// A *check* is one active rule applied to one document or, for workspace
/// rules, to the workspace. It is *applicable* if the rule supports the
/// document's format and finds something to judge, *performed* if it judged at
/// least part of that, and *skipped* if it could judge nothing because facts
/// are unknown.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    /// Findings, skipped checks and failures.
    pub report: Report,
    /// Active rules, ordered by ID, that found something to validate
    /// externally although the caller supplied [`ResourceResults::disabled`].
    /// The report does not mention them.
    pub unvalidated: Vec<&'static Rule>,
    performed: bool,
}

impl Analysis {
    /// Whether there were applicable checks, but none could be performed. Such
    /// a report has no findings, yet it is not a success.
    #[must_use]
    pub fn all_skipped(&self) -> bool {
        !self.performed && !(self.report.skipped.is_empty() && self.unvalidated.is_empty())
    }

    fn record(
        &mut self,
        workspace: &Workspace,
        rule: &'static Rule,
        severity: Severity,
        sink: Sink,
    ) {
        self.performed |= sink.has_performed();
        if sink.unvalidated
            && self
                .unvalidated
                .last()
                .is_none_or(|r| r.meta.id != rule.meta.id)
        {
            self.unvalidated.push(rule);
        }
        let Sink {
            findings, skipped, ..
        } = sink;
        self.report.diagnostics.extend(
            findings
                .into_iter()
                .map(|f| to_diagnostic(workspace, rule, severity, f)),
        );
        self.report
            .skipped
            .extend(skipped.into_iter().map(|s| to_skipped(workspace, rule, s)));
    }
}

/// A configured linter.
#[derive(Debug, Clone)]
pub struct Linter {
    config: Config,
    /// Compiled from `config`, which therefore must not change.
    matchers: Matchers,
    rules: Vec<(&'static Rule, Severity)>,
}

impl Linter {
    /// Creates a linter after validating the configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if the configuration is invalid.
    pub fn new(config: Config) -> Result<Self, ConfigError> {
        let matchers = config.compile()?;
        let rules = resolve_rules(&config)?;
        Ok(Self {
            config,
            matchers,
            rules,
        })
    }

    /// The effective configuration.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Enabled rules with their effective severities, ordered by ID.
    #[must_use]
    pub fn rules(&self) -> &[(&'static Rule, Severity)] {
        &self.rules
    }

    /// Computes what the caller must supply for a complete analysis of
    /// `workspace`: unknown paths, documents needed for anchors, directory
    /// listings, and external URLs. URLs are listed regardless of whether
    /// network validation is enabled; the caller decides.
    #[must_use]
    pub fn requirements(&self, workspace: &Workspace) -> Requirements {
        let resources = ResourceResults::disabled();
        let suggestions = Suggestions::default();
        let mut requirements = Requirements::default();
        for (rule, _) in &self.rules {
            match rule.needs {
                Needs::Nothing => {}
                Needs::Document(needs) => {
                    for document in self.target_documents(workspace) {
                        if !applies(rule, document.parsed) {
                            continue;
                        }
                        let ctx = DocumentContext {
                            source: document.source,
                            parsed: document.parsed,
                            workspace,
                            config: &self.config,
                            matchers: &self.matchers,
                            suggestions: &suggestions,
                            resources: &resources,
                        };
                        needs(&ctx, &mut requirements);
                    }
                }
                Needs::Workspace(needs) => {
                    let ctx = WorkspaceContext {
                        workspace,
                        config: &self.config,
                        matchers: &self.matchers,
                    };
                    needs(&ctx, &mut requirements);
                }
            }
        }
        requirements
    }

    /// Analyzes all targets of `workspace`.
    #[must_use]
    pub fn check_workspace(&self, workspace: &Workspace, resources: &ResourceResults) -> Report {
        self.analyze(workspace, resources).report
    }

    /// Like [`Linter::check_workspace`], but also tells whether any applicable
    /// check was performed.
    #[must_use]
    pub fn analyze(&self, workspace: &Workspace, resources: &ResourceResults) -> Analysis {
        self.analyze_with(workspace, resources, &Suggestions::default())
    }

    /// Like [`Linter::analyze`], with a given limit of the effort for suggestions.
    pub(crate) fn analyze_with(
        &self,
        workspace: &Workspace,
        resources: &ResourceResults,
        suggestions: &Suggestions,
    ) -> Analysis {
        let mut analysis = Analysis::default();
        let report = &mut analysis.report;
        for path in workspace.targets() {
            match self.format(workspace, path) {
                Some(Err(unsupported)) => report.failures.push(OperationalFailure {
                    path: Some(path.clone()),
                    message: unsupported.to_string(),
                }),
                Some(Ok(_)) => report.documents_checked += 1,
                None => {}
            }
        }

        for (rule, severity) in &self.rules {
            match rule.check {
                Check::Document(check) => {
                    for document in self.target_documents(workspace) {
                        if !rule.meta.formats.includes(document.parsed.format) {
                            continue;
                        }
                        let mut sink = Sink::default();
                        if !applies(rule, document.parsed) {
                            sink.skip_incomplete(document.source.path());
                            analysis.record(workspace, rule, *severity, sink);
                            continue;
                        }
                        let ctx = DocumentContext {
                            source: document.source,
                            parsed: document.parsed,
                            workspace,
                            config: &self.config,
                            matchers: &self.matchers,
                            suggestions,
                            resources,
                        };
                        check(&ctx, &mut sink);
                        analysis.record(workspace, rule, *severity, sink);
                    }
                }
                Check::Workspace(check) => {
                    let ctx = WorkspaceContext {
                        workspace,
                        config: &self.config,
                        matchers: &self.matchers,
                    };
                    let mut sink = Sink::default();
                    check(&ctx, &mut sink);
                    analysis.record(workspace, rule, *severity, sink);
                }
            }
        }
        analysis.report.normalize();
        analysis
    }

    /// The format of a known document as the configuration sees it: formats
    /// that are not enabled in `files.formats` are unsupported.
    #[must_use]
    pub fn format(
        &self,
        workspace: &Workspace,
        path: &RelPath,
    ) -> Option<Result<InputFormat, UnsupportedFormat>> {
        workspace.format(path).map(|format| match format {
            Ok(f) if !self.config.files.enables(*f) => Err(UnsupportedFormat::not_enabled(*f)),
            other => other.clone(),
        })
    }

    /// Analyzable lint targets in enabled formats, parsed.
    fn target_documents<'w>(
        &'w self,
        workspace: &'w Workspace,
    ) -> impl Iterator<Item = DocumentRef<'w>> + 'w {
        workspace
            .targets()
            .filter(|path| matches!(self.format(workspace, path), Some(Ok(_))))
            .filter_map(|path| workspace.document(path))
    }

    /// Analyzes a single in-memory document without any knowledge of the
    /// surrounding project. Checks that need such knowledge (local link
    /// targets, directory organization) are reported as skipped.
    #[must_use]
    pub fn check_document(&self, document: SourceDocument) -> Report {
        let mut workspace = Workspace::new();
        workspace.add_target(document);
        self.check_workspace(&workspace, &ResourceResults::disabled())
    }
}

/// Whether a rule runs on a document: its format must match, and
/// format-independent rules need complete semantics.
fn applies(rule: &Rule, parsed: &ParsedDocument) -> bool {
    rule.meta.formats.includes(parsed.format)
        && (parsed.complete || !matches!(rule.meta.formats, Formats::Any))
}

fn location(workspace: &Workspace, path: RelPath, span: Option<Span>) -> Location {
    let positions = span.and_then(|span| {
        let source = workspace.source(&path)?;
        Some((source.line_col(span.start), source.line_col(span.end)))
    });
    Location {
        path,
        span,
        start: positions.map(|p| p.0),
        end: positions.map(|p| p.1),
    }
}

fn to_diagnostic(
    workspace: &Workspace,
    rule: &Rule,
    severity: Severity,
    finding: Finding,
) -> Diagnostic {
    Diagnostic {
        rule_id: rule.meta.id.to_owned(),
        rule_name: rule.meta.name.to_owned(),
        severity,
        message: finding.message,
        location: location(workspace, finding.path, finding.span),
        related: finding
            .related
            .into_iter()
            .map(|r| RelatedLocation {
                location: location(workspace, r.path, r.span),
                message: r.message,
            })
            .collect(),
        explanation: finding.explanation,
        help: finding.help,
        fix: finding.fix,
    }
}

fn to_skipped(workspace: &Workspace, rule: &Rule, skip: Skip) -> SkippedCheck {
    SkippedCheck {
        rule_id: rule.meta.id.to_owned(),
        rule_name: rule.meta.name.to_owned(),
        location: location(workspace, skip.path, skip.span),
        reason: skip.reason,
    }
}

#[cfg(test)]
mod fix_structure;
#[cfg(test)]
mod hostile_input;
#[cfg(test)]
mod nothing_to_judge;
#[cfg(test)]
mod rule_examples;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::testing::yadr_config;

    fn doc(path: &str, text: &str) -> SourceDocument {
        SourceDocument::new(RelPath::new(path).expect("path"), text)
    }

    const VALID: &str = "# Use X\n\n## Context and Problem Statement\n\nWhy.\n\n## Considered Options\n\n* X\n* Y\n\n## Decision Outcome\n\nChosen option: \"X\", because it fits.\n";

    #[test]
    fn valid_document_has_no_diagnostics() {
        let linter = Linter::new(Config::default()).expect("config");
        let report = linter.check_document(doc("0001-use-x.md", VALID));
        assert_eq!(report.diagnostics, vec![], "{:#?}", report.diagnostics);
        assert_eq!(report.documents_checked, 1);
    }

    #[test]
    fn content_is_judged_without_a_path() {
        let linter = Linter::new(yadr_config()).expect("config");
        let madr = VALID.replace("* Y", "- Y \n") + "\n# B\n\n[x](#none) [y](y.md)\n";
        let yadr = "title: \nfoo: 1\ndecision-outcome:\n  chosen-option: \"[x](0002-y.md)\"\n";
        for (path, text) in [("0001-x.md", madr.as_str()), ("0001-x.yaml", yadr)] {
            let label = RelPath::new(path).expect("path");
            let unnamed = SourceDocument::without_path(label.clone(), text);
            assert_eq!(unnamed.known_path(), None);
            let report = linter.check_document(unnamed.clone());
            let named = linter.check_document(doc(path, text));
            assert!(report.diagnostics.len() > 2, "{:#?}", report.diagnostics);
            assert_eq!(report.diagnostics, named.diagnostics);
            assert_eq!(report.documents_checked, 1);

            // Neither the number nor the target of the relative link is known.
            let mut workspace = Workspace::new();
            workspace.add_target(unnamed);
            let adr = &workspace.document(&label).expect("document").parsed.adr;
            assert_eq!(adr.id, None);
            assert_eq!(adr.references, []);
        }
    }

    #[test]
    fn valid_yadr_document_has_no_diagnostics() {
        let linter = Linter::new(yadr_config()).expect("config");
        let report = linter.check_document(doc(
            "0001-use-postgresql.yaml",
            crate::rules::testing::VALID_YADR,
        ));
        assert_eq!(report.diagnostics, vec![], "{:#?}", report.diagnostics);
        assert_eq!(report.documents_checked, 1);
    }

    #[test]
    fn unsupported_format_is_an_operational_failure() {
        let linter = Linter::new(Config::default()).expect("config");
        let report = linter.check_document(doc("0001-x.yaml", "title: x\n"));
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.documents_checked, 0);
        assert!(report.diagnostics.is_empty());
    }

    #[test]
    fn yadr_is_checked_when_enabled() {
        let linter = Linter::new(yadr_config()).expect("config");
        let report = linter.check_document(doc("0001-x.yaml", "title: x\n"));
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert_eq!(report.documents_checked, 1);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.rule_name == "missing-context")
        );
    }

    #[test]
    fn unreadable_documents_skip_format_independent_rules() {
        let linter = Linter::new(yadr_config()).expect("config");
        let report = linter.check_document(doc("0001-x.yaml", "title: [x\n"));
        assert!(
            report
                .diagnostics
                .iter()
                .all(|d| d.rule_name == "yadr-syntax"),
            "{:?}",
            report.diagnostics
        );
        assert_eq!(report.diagnostics.len(), 1);
        assert!(
            report
                .skipped
                .iter()
                .any(|s| s.rule_name == "missing-title")
        );
    }

    /// Whether every applicable check of the given rules was skipped, and the
    /// rules without external validation. The documents are lint targets of
    /// unlisted directories.
    fn all_skipped(
        mut config: Config,
        rules: &[&str],
        docs: &[(&str, &str)],
        resources: &ResourceResults,
    ) -> (bool, Vec<&'static str>) {
        config.lint.select = rules.iter().map(|&r| r.to_owned()).collect();
        let mut ws = Workspace::new();
        for (path, text) in docs {
            ws.add_target(doc(path, text));
        }
        ws.add_file(RelPath::new("known.png").expect("path"));
        let analysis = Linter::new(config).expect("config").analyze(&ws, resources);
        (
            analysis.all_skipped(),
            analysis.unvalidated.iter().map(|r| r.meta.id).collect(),
        )
    }

    #[test]
    fn analysis_tells_whether_every_applicable_check_was_skipped() {
        let skipped = |rules: &[&str], docs: &[(&str, &str)]| {
            all_skipped(yadr_config(), rules, docs, &ResourceResults::disabled()).0
        };
        let md = ("0001-a.md", "# T\n");
        // One rule that judges the document is enough, also if it passes.
        assert!(skipped(&["MG503", "MG504"], &[md]));
        assert!(!skipped(&["MG503", "MG101"], &[md]));
        // Nothing applicable is not the same as skipped, and does not count
        // as performed: another format, no link, no date, no policy.
        for rule in [
            "MG114", "MG115", "MG116", "MG117", "MG602", "MG301", "MG302", "MG304", "MG207",
            "MG208", "MG209",
        ] {
            assert!(!skipped(&[rule], &[md]), "{rule}");
            assert!(skipped(&[rule, "MG503"], &[md]), "{rule}");
        }
        let mut config = Config::default();
        config.organization.require_contiguous_numbers = false;
        let disabled = ResourceResults::disabled();
        assert!(!all_skipped(config.clone(), &["MG504"], &[md], &disabled).0);
        assert!(all_skipped(config, &["MG503", "MG504"], &[md], &disabled).0);
        // Without documents, nothing is applicable.
        assert!(!skipped(&["MG"], &[]));
        // MG304 judges how a path is written, not whether its target exists.
        let external = ("0001-a.md", "[a](https://a.example/)\n");
        assert!(!skipped(&["MG304"], &[external]));
        assert!(skipped(&["MG304", "MG305"], &[external]));
        let local = ("0002-b.md", "[a](unknown.png)\n");
        assert!(!skipped(&["MG304", "MG305"], &[external, local]));
        assert!(!skipped(&["MG304", "MG503"], &[local]));
        // One of several links or documents was judged.
        let unknown = ("0001-a.md", "[a](unknown.png)\n");
        assert!(skipped(&["MG301"], &[unknown]));
        assert!(!skipped(
            &["MG301"],
            &[("0001-a.md", "[a](unknown.png) [b](known.png)\n")]
        ));
        assert!(!skipped(
            &["MG301"],
            &[unknown, ("0002-b.md", "[b](known.png)\n")]
        ));
        assert!(skipped(&["MG301"], &[unknown, ("0002-b.md", "# T\n")]));
        assert!(!skipped(
            &["MG302"],
            &[("0001-a.md", "# T\n[a](x.md#y) [b](#t)\n")]
        ));
        // Only `yadr-syntax` can judge unreadable documents.
        let broken = ("0001-a.yaml", "title: [x\n");
        assert!(skipped(&["MG101"], &[broken]));
        for rule in ["MG115", "MG116", "MG117", "MG602"] {
            assert!(skipped(&[rule, "MG301"], &[broken]), "{rule}");
            let text =
                "title: x\nconsidered-options: [&a A]\npros-and-cons-of-the-options: {a: }\n";
            let readable = ("0002-b.yaml", text);
            assert!(!skipped(&[rule], &[broken, readable]), "{rule}");
            assert!(!skipped(&[rule, "MG114"], &[broken]), "{rule}");
        }
        assert!(!skipped(&["MG101"], &[broken, ("0002-b.md", "# T\n")]));
        assert!(!skipped(&["MG101", "yadr-syntax"], &[broken]));
    }

    #[test]
    fn analysis_names_rules_without_external_validation() {
        let link = ("0001-a.md", "[a](https://a.example/)\n");
        let plain = ("0002-b.md", "# T\n");
        let run = |rules: &[&str], docs: &[(&str, &str)], resources: &ResourceResults| {
            let mut config = Config::default();
            config.links.exclude = vec!["https://excluded.example/".into()];
            all_skipped(config, rules, docs, resources)
        };
        let off = ResourceResults::disabled();
        assert_eq!(run(&["MG305"], &[link], &off), (true, vec!["MG305"]));
        assert_eq!(run(&["MG305"], &[link, plain], &off), (true, vec!["MG305"]));
        assert_eq!(run(&["MG305"], &[plain], &off), (false, vec![]));
        let excluded = ("0001-a.md", "[a](https://excluded.example/)\n");
        assert_eq!(run(&["MG305"], &[excluded], &off), (false, vec![]));
        assert_eq!(run(&["MG"], &[link], &off), (false, vec!["MG305"]));
        // The report does not mention validation nobody asked for.
        let linter = Linter::new(Config::default()).expect("config");
        let report = linter.check_document(doc(link.0, link.1));
        assert!(report.skipped.iter().all(|s| s.rule_id != "MG305"));

        // Validated, but without a result; then one of two links with one.
        let mut on = ResourceResults::enabled();
        assert_eq!(run(&["MG305"], &[link], &on), (true, vec![]));
        on.insert("https://b.example/", crate::ResourceOutcome::Valid);
        let both = ("0001-a.md", "<https://a.example/> <https://b.example/>\n");
        assert_eq!(run(&["MG305"], &[both], &on), (false, vec![]));
    }

    #[test]
    fn severity_override_and_ignore_apply() {
        let mut config = Config::default();
        config.severity.insert("MG101".into(), Severity::Info);
        config.lint.ignore = vec!["MG102".into()];
        let linter = Linter::new(config).expect("config");
        let report = linter.check_document(doc("0001-x.md", "## Considered Options\n\n* a\n"));
        let mg101 = report
            .diagnostics
            .iter()
            .find(|d| d.rule_id == "MG101")
            .expect("MG101");
        assert_eq!(mg101.severity, Severity::Info);
        assert!(report.diagnostics.iter().all(|d| d.rule_id != "MG102"));
    }

    #[test]
    fn output_is_independent_of_insertion_order() {
        let linter = Linter::new(Config::default()).expect("config");
        let docs = [doc("b/0001-x.md", "# B\n"), doc("a/0001-y.md", "- x\n")];
        let mut ws1 = Workspace::new();
        let mut ws2 = Workspace::new();
        for d in docs.iter() {
            ws1.add_target(d.clone());
        }
        for d in docs.iter().rev() {
            ws2.add_target(d.clone());
        }
        let r1 = linter.check_workspace(&ws1, &ResourceResults::disabled());
        let r2 = linter.check_workspace(&ws2, &ResourceResults::disabled());
        assert_eq!(r1, r2);
        assert!(
            r1.diagnostics
                .windows(2)
                .all(|w| w[0].location <= w[1].location)
        );
    }

    #[test]
    fn locations_have_line_and_column() {
        let linter = Linter::new(Config::default()).expect("config");
        let report = linter.check_document(doc("0001-x.md", "# A\n\n# B\n"));
        let d = report
            .diagnostics
            .iter()
            .find(|d| d.rule_id == "MG109")
            .expect("MG109");
        assert_eq!(d.location.start.map(|p| (p.line, p.column)), Some((3, 1)));
    }
}
