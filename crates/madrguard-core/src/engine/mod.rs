//! The lint engine: runs the configured rules over a workspace.
//!
//! The engine knows nothing about individual rules. It selects rules from
//! the registry according to the configuration, runs document rules for
//! every analyzable target whose format they support, runs workspace rules
//! once, and converts findings into deterministic, ordered diagnostics.

use crate::config::{Config, ConfigError, resolve_rules};
use crate::diagnostics::{
    Diagnostic, Location, OperationalFailure, RelatedLocation, Report, Severity, SkippedCheck,
};
use crate::formats::{InputFormat, ParsedDocument, UnsupportedFormat};
use crate::resources::{Requirements, ResourceResults};
use crate::rules::{
    Check, DocumentContext, Finding, Formats, Needs, Rule, Sink, Skip, WorkspaceContext,
};
use crate::source::{RelPath, SourceDocument, Span};
use crate::workspace::{DocumentRef, Workspace};

/// A configured linter.
#[derive(Debug, Clone)]
pub struct Linter {
    config: Config,
    rules: Vec<(&'static Rule, Severity)>,
}

impl Linter {
    /// Creates a linter after validating the configuration.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] if the configuration is invalid.
    pub fn new(config: Config) -> Result<Self, ConfigError> {
        config.validate()?;
        let rules = resolve_rules(&config)?;
        Ok(Self { config, rules })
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
                            resources: &resources,
                        };
                        needs(&ctx, &mut requirements);
                    }
                }
                Needs::Workspace(needs) => {
                    let ctx = WorkspaceContext {
                        workspace,
                        config: &self.config,
                        resources: &resources,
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
        let mut report = Report::default();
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
            let mut sink = Sink::default();
            match rule.check {
                Check::Document(check) => {
                    for document in self.target_documents(workspace) {
                        if !rule.meta.formats.includes(document.parsed.format) {
                            continue;
                        }
                        if !applies(rule, document.parsed) {
                            // Absent elements are unknown, not missing.
                            sink.skip(
                                document.source.path().clone(),
                                None,
                                "the document could not be read; see the format's syntax rule",
                            );
                            continue;
                        }
                        let ctx = DocumentContext {
                            source: document.source,
                            parsed: document.parsed,
                            workspace,
                            config: &self.config,
                            resources,
                        };
                        check(&ctx, &mut sink);
                    }
                }
                Check::Workspace(check) => {
                    let ctx = WorkspaceContext {
                        workspace,
                        config: &self.config,
                        resources,
                    };
                    check(&ctx, &mut sink);
                }
            }
            let Sink { findings, skipped } = sink;
            report.diagnostics.extend(
                findings
                    .into_iter()
                    .map(|f| to_diagnostic(workspace, rule, *severity, f)),
            );
            report
                .skipped
                .extend(skipped.into_iter().map(|s| to_skipped(workspace, rule, s)));
        }
        report.normalize();
        report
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
mod tests {
    use super::*;
    use crate::rules::REGISTRY;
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

    #[test]
    fn every_rule_runs_without_panicking_on_hostile_input() {
        // Malformed and edge-case documents must produce diagnostics, not panics.
        let inputs = [
            "",
            "\u{feff}",
            "---\n",
            "---\n: : :\n---\n",
            "---\nkey: [unclosed\n---\n# T\n",
            "#\n\n##\n",
            "* \n- \n+ \n",
            "[x](<>) ![y]() [z](#) [w](../../../../x)",
            "\r\n\r\n# T\r\n",
            "```\nunterminated code",
            "# Ünïcödé 🚀\n\n## Décision Outcome\n",
        ];
        let linter = Linter::new(Config::default()).expect("config");
        assert_eq!(linter.rules().len(), REGISTRY.len());
        for input in inputs {
            let _ = linter.check_document(doc("0001-x.md", input));
        }
    }
}
