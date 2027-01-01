//! Rule definitions and the static rule registry.
//!
//! Callers read the metadata of the rules through [`registry`] and [`find`].
//! They cannot create rules: the contract between the rules and the engine is
//! internal to this crate.
//!
//! A rule is a [`Rule`] value: static metadata plus a plain function. To add
//! a rule, create a file with a `pub(crate) const RULE: Rule`, add one entry
//! to `REGISTRY`, and write tests and documentation. The engine itself does
//! not change.
//!
//! Rules are pure: they read an immutable context, never perform I/O, and
//! report through a `Sink`. They must not depend on other rules or on the
//! order in which rules run.

mod links;
mod metadata;
mod organization;
mod semantic;
mod structure;
mod style;
mod suggestions;

#[cfg(test)]
mod option_keys;
#[cfg(test)]
pub(crate) mod testing;

use std::fmt;

use serde::Serialize;

pub(crate) use suggestions::Suggestions;

use crate::config::{Config, Matchers};
use crate::diagnostics::{Fix, Severity};
use crate::formats::madr::MarkdownSyntax;
use crate::formats::yadr::YadrSyntax;
use crate::formats::{InputFormat, ParsedDocument};
use crate::model::Adr;
use crate::resources::{Requirements, ResourceResults};
use crate::source::{RelPath, SourceDocument, Span};
use crate::workspace::Workspace;

/// Rule category, reflected in the ID range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// MG1xx: document structure.
    Structure,
    /// MG2xx: metadata (YAML front matter).
    Metadata,
    /// MG3xx: links and referenced resources.
    Links,
    /// MG4xx: Markdown style.
    Style,
    /// MG5xx: organization of ADR directories.
    Organization,
    /// MG6xx: semantic consistency.
    Semantic,
}

impl Category {
    /// Lowercase name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Structure => "structure",
            Category::Metadata => "metadata",
            Category::Links => "links",
            Category::Style => "style",
            Category::Organization => "organization",
            Category::Semantic => "semantic",
        }
    }

    /// The ID prefix reserved for the category, such as `MG1`.
    #[must_use]
    pub fn id_prefix(self) -> &'static str {
        match self {
            Category::Structure => "MG1",
            Category::Metadata => "MG2",
            Category::Links => "MG3",
            Category::Style => "MG4",
            Category::Organization => "MG5",
            Category::Semantic => "MG6",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a rule looks at one document or the whole workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    /// Runs once per document.
    Document,
    /// Runs once per analysis.
    Workspace,
}

/// The input formats a rule applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formats {
    /// Format-independent: works on the normalized [`Adr`] model.
    Any,
    /// Only the listed formats (format-specific syntax rules).
    Only(&'static [InputFormat]),
}

impl Formats {
    /// Whether the rule applies to `format`.
    #[must_use]
    pub fn includes(self, format: InputFormat) -> bool {
        match self {
            Formats::Any => true,
            Formats::Only(list) => list.contains(&format),
        }
    }
}

impl Serialize for Formats {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Formats::Any => serializer.collect_seq(["any"]),
            Formats::Only(list) => serializer.collect_seq(list.iter().map(|f| f.as_str())),
        }
    }
}

/// Shorthand for rules that only apply to Markdown ADRs.
pub(crate) const MADR_ONLY: Formats = Formats::Only(&[InputFormat::Madr]);

/// Shorthand for syntax rules that apply to every format, such as link
/// rules. Unlike [`Formats::Any`], they read format syntax rather than the
/// normalized model, and they also run on incomplete documents: if their
/// facts are unknown then, they record a skip ([`Sink::skip_incomplete`]).
pub(crate) const ALL_FORMATS: Formats = Formats::Only(InputFormat::ALL);

/// Shorthand for rules that only apply to YADR documents. They also run on
/// incomplete documents: `yadr-syntax` reports why the document cannot be read,
/// every other rule records a skip ([`Sink::skip_incomplete`]).
pub(crate) const YADR_ONLY: Formats = Formats::Only(&[InputFormat::Yadr]);

/// A configuration setting that influences a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct RuleOption {
    /// Configuration key, such as `organization.number_width`.
    pub key: &'static str,
    /// What it does.
    pub description: &'static str,
}

/// Static rule metadata. Rule listings and documentation are generated
/// from this, so it is the single source of truth.
#[derive(Debug, Clone, Copy, Serialize)]
#[non_exhaustive]
pub struct RuleMeta {
    /// Stable identifier, never reused, such as `MG101`.
    pub id: &'static str,
    /// Stable kebab-case name, such as `missing-title`.
    pub name: &'static str,
    /// Category.
    pub category: Category,
    /// Severity unless configured otherwise.
    pub default_severity: Severity,
    /// Formats the rule applies to.
    pub formats: Formats,
    /// One-line description.
    pub summary: &'static str,
    /// Detailed description of what is checked.
    pub description: &'static str,
    /// Why the rule exists.
    pub rationale: &'static str,
    /// An example that passes the rule.
    pub valid_example: &'static str,
    /// An example that violates the rule.
    pub invalid_example: &'static str,
    /// Equivalent madrlint check IDs, for migration.
    pub madrlint: &'static [&'static str],
    /// Whether the rule offers safe automatic fixes.
    pub fixable: bool,
    /// Whether the rule needs externally supplied network results.
    pub requires_network: bool,
    /// Settings that influence the rule.
    pub options: &'static [RuleOption],
}

/// A rule's check function.
#[derive(Clone, Copy)]
pub(crate) enum Check {
    /// Runs once per analyzable document.
    Document(fn(&DocumentContext<'_>, &mut Sink)),
    /// Runs once per analysis.
    Workspace(fn(&WorkspaceContext<'_>, &mut Sink)),
}

impl fmt::Debug for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Check::Document(_) => f.write_str("Check::Document"),
            Check::Workspace(_) => f.write_str("Check::Workspace"),
        }
    }
}

/// How a rule declares what it needs from the caller.
#[derive(Clone, Copy)]
pub(crate) enum Needs {
    /// Nothing beyond the documents.
    Nothing,
    /// Per-document requirements.
    Document(fn(&DocumentContext<'_>, &mut Requirements)),
    /// Workspace-wide requirements.
    Workspace(fn(&WorkspaceContext<'_>, &mut Requirements)),
}

impl fmt::Debug for Needs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Needs::Nothing => f.write_str("Needs::Nothing"),
            Needs::Document(_) => f.write_str("Needs::Document"),
            Needs::Workspace(_) => f.write_str("Needs::Workspace"),
        }
    }
}

/// A rule: metadata, check function and declared requirements.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// Metadata.
    pub meta: RuleMeta,
    /// The check.
    pub(crate) check: Check,
    /// What the rule needs from the caller.
    pub(crate) needs: Needs,
}

impl Rule {
    /// Scope derived from the check function.
    #[must_use]
    pub fn scope(&self) -> Scope {
        match self.check {
            Check::Document(_) => Scope::Document,
            Check::Workspace(_) => Scope::Workspace,
        }
    }
}

/// Reason of checks that are skipped because the document has no known path
/// ([`SourceDocument::without_path`]).
pub(crate) const UNKNOWN_PATH: &str = "the path of the document is unknown";

/// Context for document rules.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DocumentContext<'a> {
    /// The document source.
    pub source: &'a SourceDocument,
    /// The parse result.
    pub parsed: &'a ParsedDocument,
    /// The surrounding workspace.
    pub workspace: &'a Workspace,
    /// Effective configuration.
    pub config: &'a Config,
    /// Compiled globs of the configuration.
    pub(crate) matchers: &'a Matchers,
    /// Suggestions for misspelled names, shared by the whole run.
    pub(crate) suggestions: &'a Suggestions,
    /// Supplied external validation results.
    pub resources: &'a ResourceResults,
}

impl<'a> DocumentContext<'a> {
    /// The path that identifies the document in reports. A rule that judges
    /// the document's name or location uses [`Self::known_path`] instead.
    #[must_use]
    pub fn path(&self) -> &'a RelPath {
        self.source.path()
    }

    /// The project-relative path of the document, `None` if it is unknown.
    /// Checks that need it are then skipped with [`UNKNOWN_PATH`].
    #[must_use]
    pub fn known_path(&self) -> Option<&'a RelPath> {
        self.source.known_path()
    }

    /// The normalized ADR.
    #[must_use]
    pub fn adr(&self) -> &'a Adr {
        &self.parsed.adr
    }

    /// Markdown syntax, if this is a Markdown document.
    #[must_use]
    pub fn markdown(&self) -> Option<&'a MarkdownSyntax> {
        self.parsed.markdown()
    }

    /// Starts a finding in this document.
    #[must_use]
    pub fn finding(&self, span: Span, message: impl Into<String>) -> Finding {
        Finding::new(self.path().clone(), Some(span), message)
    }

    /// YADR syntax, if this is a YADR document.
    #[must_use]
    pub fn yadr(&self) -> Option<&'a YadrSyntax> {
        self.parsed.yadr()
    }

    /// Links and images of the document: Markdown links in MADR, links in
    /// string values in YADR.
    #[must_use]
    pub fn links(&self) -> &'a [crate::links::Link] {
        match (self.markdown(), self.yadr()) {
            (Some(md), _) => &md.links,
            (None, Some(yadr)) => &yadr.links,
            (None, None) => &[],
        }
    }

    /// A span at the start of the document body (after front matter; for
    /// YADR, the root mapping), used for findings about missing elements.
    #[must_use]
    pub fn start_span(&self) -> Span {
        let start = match (self.markdown(), self.yadr().and_then(YadrSyntax::root)) {
            (Some(md), _) => md.body.start,
            (None, Some(root)) => root.span().start,
            (None, None) => 0,
        };
        Span::empty(start)
    }

    /// Picks the text for the document's format, for help texts that name
    /// format-specific syntax.
    #[must_use]
    pub fn for_format(&self, madr: &'static str, yadr: &'static str) -> &'static str {
        match self.parsed.format {
            InputFormat::Madr => madr,
            InputFormat::Yadr => yadr,
        }
    }
}

/// Context for workspace rules.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WorkspaceContext<'a> {
    /// The workspace.
    pub workspace: &'a Workspace,
    /// Effective configuration.
    pub config: &'a Config,
    /// Compiled globs of the configuration.
    pub(crate) matchers: &'a Matchers,
}

/// A secondary location in a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RelatedFinding {
    /// File.
    pub path: RelPath,
    /// Range, if any.
    pub span: Option<Span>,
    /// Explanation.
    pub message: String,
}

/// A violation reported by a rule. The engine adds rule ID, name and
/// effective severity when converting it into a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    /// File.
    pub path: RelPath,
    /// Range, if any.
    pub span: Option<Span>,
    /// Message.
    pub message: String,
    /// Optional help text.
    pub help: Option<String>,
    /// Optional explanation.
    pub explanation: Option<String>,
    /// Related locations.
    pub related: Vec<RelatedFinding>,
    /// Optional safe fix.
    pub fix: Option<Fix>,
}

impl Finding {
    /// A finding with a message.
    #[must_use]
    pub fn new(path: RelPath, span: Option<Span>, message: impl Into<String>) -> Self {
        Self {
            path,
            span,
            message: message.into(),
            help: None,
            explanation: None,
            related: Vec::new(),
            fix: None,
        }
    }

    /// Adds help text.
    #[must_use]
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Adds an explanation.
    #[must_use]
    pub fn explanation(mut self, explanation: impl Into<String>) -> Self {
        self.explanation = Some(explanation.into());
        self
    }

    /// Adds a related location.
    #[must_use]
    pub fn related(
        mut self,
        path: RelPath,
        span: Option<Span>,
        message: impl Into<String>,
    ) -> Self {
        self.related.push(RelatedFinding {
            path,
            span,
            message: message.into(),
        });
        self
    }

    /// Attaches a fix.
    #[must_use]
    pub fn fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }
}

/// A check that could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Skip {
    /// File.
    pub path: RelPath,
    /// Range, if any.
    pub span: Option<Span>,
    /// Reason.
    pub reason: String,
}

/// Collects the output of one run of a rule: on one document, or on the
/// workspace.
///
/// A run that records nothing counts as performed without findings. That is
/// right for a rule that makes a statement about the whole document. A rule
/// that judges elements that may be absent says so with
/// [`Sink::not_applicable`], and one that can skip with [`Sink::performed`].
#[derive(Debug, Default)]
pub(crate) struct Sink {
    pub(crate) findings: Vec<Finding>,
    pub(crate) skipped: Vec<Skip>,
    pub(crate) unvalidated: bool,
    performed: bool,
    not_applicable: bool,
}

impl Sink {
    /// Reports a violation.
    pub fn report(&mut self, finding: Finding) {
        self.findings.push(finding);
    }

    /// Records a check that could not be performed.
    pub fn skip(&mut self, path: RelPath, span: Option<Span>, reason: impl Into<String>) {
        self.skipped.push(Skip {
            path,
            span,
            reason: reason.into(),
        });
    }

    /// Records that the check could not be performed because the document could
    /// not be read ([`ParsedDocument::complete`] is `false`): its content is
    /// unknown, not missing.
    pub(crate) fn skip_incomplete(&mut self, path: &RelPath) {
        self.skip(
            path.clone(),
            None,
            "the document could not be read; see the format's syntax rule",
        );
    }

    /// Records that something was judged, although the run may skip other
    /// parts, such as one of several links. Findings imply it.
    pub fn performed(&mut self) {
        self.performed = true;
    }

    /// Records that there is nothing to judge, for example no link, unless
    /// the run also records a finding, a skip or a performed part.
    pub fn not_applicable(&mut self) {
        self.not_applicable = true;
    }

    /// Records that the rule needs external validation, which the caller did
    /// not perform ([`ResourceResults::disabled`]). This is not a skipped
    /// check in the report: the caller did not ask for the validation.
    pub fn unvalidated(&mut self) {
        self.unvalidated = true;
    }

    /// Whether the run judged anything.
    pub(crate) fn has_performed(&self) -> bool {
        self.performed
            || !self.findings.is_empty()
            || (self.skipped.is_empty() && !self.unvalidated && !self.not_applicable)
    }
}

/// All rules, ordered by ID. This is the only place rules are registered.
pub(crate) static REGISTRY: &[&Rule] = &[
    &structure::missing_title::RULE,
    &structure::missing_context::RULE,
    &structure::missing_considered_options::RULE,
    &structure::missing_decision_outcome::RULE,
    &structure::empty_section::RULE,
    &structure::missing_chosen_option::RULE,
    &structure::chosen_option_not_first::RULE,
    &structure::missing_justification::RULE,
    &structure::multiple_titles::RULE,
    &structure::heading_level::RULE,
    &structure::misplaced_subsection::RULE,
    &structure::title_not_first::RULE,
    &structure::section_order::RULE,
    &structure::yadr_syntax::RULE,
    &structure::yadr_unknown_key::RULE,
    &structure::yadr_value_type::RULE,
    &structure::yadr_missing_element::RULE,
    &metadata::front_matter_syntax::RULE,
    &metadata::duplicate_key::RULE,
    &metadata::trailing_whitespace::RULE,
    &metadata::line_length::RULE,
    &metadata::empty_value::RULE,
    &metadata::value_type::RULE,
    &metadata::review_due::RULE,
    &metadata::missing_required::RULE,
    &metadata::policy_violation::RULE,
    &links::missing_local_target::RULE,
    &links::invalid_anchor::RULE,
    &links::missing_root_relative_target::RULE,
    &links::nonportable_path::RULE,
    &links::broken_external_link::RULE,
    &style::list_marker::RULE,
    &style::trailing_whitespace::RULE,
    &organization::invalid_filename::RULE,
    &organization::duplicate_number::RULE,
    &organization::numbering_start::RULE,
    &organization::numbering_gap::RULE,
    &organization::unexpected_file::RULE,
    &semantic::unknown_chosen_option::RULE,
    &semantic::unknown_option_id::RULE,
];

/// All registered rules, ordered by ID.
#[must_use]
pub fn registry() -> &'static [&'static Rule] {
    REGISTRY
}

/// Looks up a rule by ID (case-insensitive) or name.
#[must_use]
pub fn find(key: &str) -> Option<&'static Rule> {
    REGISTRY
        .iter()
        .copied()
        .find(|r| r.meta.id.eq_ignore_ascii_case(key) || r.meta.name == key)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::testing::{path, unreadable_yadr, yadr_config};
    use super::*;
    use crate::engine::Linter;

    #[test]
    fn ids_and_names_are_unique() {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for rule in REGISTRY {
            assert!(
                ids.insert(rule.meta.id),
                "duplicate rule id {}",
                rule.meta.id
            );
            assert!(
                names.insert(rule.meta.name),
                "duplicate rule name {}",
                rule.meta.name
            );
        }
        // A name must never look like an ID and vice versa.
        for rule in REGISTRY {
            assert!(!ids.contains(rule.meta.name));
        }
    }

    #[test]
    fn ids_are_well_formed_sorted_and_in_category_range() {
        let mut previous = "";
        for rule in REGISTRY {
            let id = rule.meta.id;
            assert!(
                id.len() == 5
                    && id.starts_with("MG")
                    && id[2..].bytes().all(|b| b.is_ascii_digit()),
                "{id}"
            );
            assert!(
                id.starts_with(rule.meta.category.id_prefix()),
                "{id} not in {} range",
                rule.meta.category
            );
            assert!(id > previous, "registry not sorted at {id}");
            previous = id;
        }
    }

    #[test]
    fn names_are_kebab_case() {
        for rule in REGISTRY {
            let name = rule.meta.name;
            assert!(
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{name}"
            );
        }
    }

    #[test]
    fn metadata_is_documented() {
        for rule in REGISTRY {
            let m = &rule.meta;
            assert!(
                !m.summary.is_empty() && !m.description.is_empty() && !m.rationale.is_empty(),
                "{}",
                m.id
            );
            assert!(
                !m.valid_example.is_empty() && !m.invalid_example.is_empty(),
                "{}",
                m.id
            );
            assert_ne!(m.valid_example, m.invalid_example, "{}", m.id);
        }
    }

    /// Also a rule that is added later has to skip, or to be `yadr-syntax`.
    #[test]
    fn every_rule_but_yadr_syntax_skips_unreadable_documents() {
        // Without a required field, MG208 and MG209 are not applicable.
        let policy = "[[metadata.fields]]\nname = \"team\"\nrequired = true\n";
        let mut config = yadr_config();
        config.metadata = Config::from_toml_str(policy).expect("valid").metadata;
        let document_rules = REGISTRY
            .iter()
            .filter(|r| r.scope() == Scope::Document && r.meta.formats.includes(InputFormat::Yadr));
        for rule in document_rules {
            let id = rule.meta.id;
            config.lint.select = vec![id.to_owned()];
            let linter = Linter::new(config.clone()).expect("config");
            for text in unreadable_yadr("text") {
                let label = path("adr/0001-x.yaml");
                let mut ws = Workspace::new();
                ws.add_target(SourceDocument::new(label.clone(), text.as_str()));
                let analysis = linter.analyze(&ws, &ResourceResults::disabled());
                let report = &analysis.report;
                if id == "MG114" {
                    assert_eq!(report.diagnostics.len(), 1, "{text:.80}");
                    assert_eq!(report.skipped, [], "{text:.80}");
                    assert!(!analysis.all_skipped());
                    continue;
                }
                assert_eq!(report.diagnostics, [], "{id} {text:.80}");
                assert_eq!(report.skipped.len(), 1, "{id} {text:.80}");
                assert!(analysis.all_skipped(), "{id} {text:.80}");
                let skip = &report.skipped[0];
                assert_eq!((&skip.location.path, skip.location.span), (&label, None));
                let expected = if ["MG208", "MG209"].contains(&id) {
                    "the metadata could not be read"
                } else {
                    "the document could not be read; see the format's syntax rule"
                };
                assert_eq!(skip.reason, expected, "{id}");
            }
        }
    }

    #[test]
    fn madrlint_mappings_are_unique() {
        let mut seen = HashSet::new();
        for rule in REGISTRY {
            for id in rule.meta.madrlint {
                assert!(seen.insert(*id), "madrlint check {id} mapped twice");
            }
        }
    }

    #[test]
    fn find_by_id_and_name() {
        assert_eq!(find("mg101").map(|r| r.meta.name), Some("missing-title"));
        assert_eq!(find("missing-title").map(|r| r.meta.id), Some("MG101"));
        assert!(find("MG999").is_none());
    }
}
