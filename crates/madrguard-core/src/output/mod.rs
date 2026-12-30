//! Serializable output shapes shared by all front ends.
//!
//! The CLI's `--format json`, `rules --format json` and the WebAssembly
//! bindings produce the same structures, so consumers can rely on one schema.
//! This module only defines data; serializing it to text is up to the caller.
//!
//! [`sarif`] maps the same report to SARIF 2.1.0, an additional standardized
//! format, and [`gitlab`] maps it to a GitLab Code Quality report; the
//! [`Report`] stays the only internal model of findings.
//! [`AdrOutput`] exposes the content of a parsed ADR for display.

pub mod gitlab;
pub mod sarif;

use serde::Serialize;

use crate::diagnostics::{Report, Severity};
use crate::formats::ParsedDocument;
use crate::model::Adr;
use crate::rules::{REGISTRY, Rule, RuleMeta, Scope};

/// Version of the report schema. Incremented on breaking changes.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// Name of the tool as reported in [`ReportOutput`].
pub const TOOL_NAME: &str = "madrguard";

/// Version of the tool as reported in [`ReportOutput`].
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Home page of the tool.
pub const TOOL_INFORMATION_URI: &str = "https://github.com/ungerts/madrguard";

/// Rule reference; each rule has an anchor such as `#mg101-missing-title`.
pub const RULES_DOCUMENTATION_URI: &str =
    "https://github.com/ungerts/madrguard/blob/main/docs/rules/README.md";

/// Counts of diagnostics by severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// Errors.
    pub errors: usize,
    /// Warnings.
    pub warnings: usize,
    /// Infos.
    pub infos: usize,
    /// Diagnostics with a safe fix.
    pub fixable: usize,
}

impl Counts {
    /// Counts the diagnostics of a report.
    #[must_use]
    pub fn of(report: &Report) -> Self {
        let mut counts = Self::default();
        for d in &report.diagnostics {
            match d.severity {
                Severity::Error => counts.errors += 1,
                Severity::Warning => counts.warnings += 1,
                Severity::Info => counts.infos += 1,
            }
            if d.fix.is_some() {
                counts.fixable += 1;
            }
        }
        counts
    }
}

/// Name and version of the producing tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Tool {
    /// Tool name.
    pub name: &'static str,
    /// Tool version.
    pub version: &'static str,
}

/// Summary of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Diagnostic counts.
    #[serde(flatten)]
    pub counts: Counts,
    /// Number of skipped checks.
    pub skipped: usize,
    /// Number of operational failures.
    pub failures: usize,
    /// Number of fixes applied before the final analysis.
    pub fixes_applied: usize,
    /// Failure threshold the run was evaluated against.
    pub fail_on: Severity,
}

/// A report with schema version, tool information and summary.
#[derive(Debug, Clone, Serialize)]
pub struct ReportOutput<'a> {
    /// See [`REPORT_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The producing tool.
    pub tool: Tool,
    /// Summary counts.
    pub summary: Summary,
    /// The report itself, flattened into the output.
    #[serde(flatten)]
    pub report: &'a Report,
}

impl<'a> ReportOutput<'a> {
    /// Wraps a report.
    #[must_use]
    pub fn new(report: &'a Report, fail_on: Severity, fixes_applied: usize) -> Self {
        Self {
            schema_version: REPORT_SCHEMA_VERSION,
            tool: Tool {
                name: TOOL_NAME,
                version: TOOL_VERSION,
            },
            summary: Summary {
                counts: Counts::of(report),
                skipped: report.skipped.len(),
                failures: report.failures.len(),
                fixes_applied,
                fail_on,
            },
            report,
        }
    }
}

/// The content of one parsed ADR, for front ends that display it.
#[derive(Debug, Clone, Serialize)]
pub struct AdrOutput<'a> {
    /// See [`ParsedDocument::complete`].
    pub complete: bool,
    /// Index of the chosen option among the considered options, if the
    /// outcome names one of them.
    pub chosen_option: Option<usize>,
    /// The normalized ADR.
    pub adr: &'a Adr,
}

impl<'a> AdrOutput<'a> {
    /// Wraps the content of a parsed document.
    #[must_use]
    pub fn new(parsed: &'a ParsedDocument) -> Self {
        let adr = &parsed.adr;
        let chosen_option = adr
            .outcome
            .as_ref()
            .and_then(|o| o.chosen.as_ref())
            .zip(adr.considered_options.as_ref())
            .and_then(|(chosen, options)| options.position(&chosen.title.value));
        Self {
            complete: parsed.complete,
            chosen_option,
            adr,
        }
    }
}

/// Metadata of one rule as listed by `rules --format json`.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct RuleEntry {
    /// Rule metadata.
    #[serde(flatten)]
    pub meta: &'static RuleMeta,
    /// Whether the rule needs one document or the whole project.
    pub scope: Scope,
}

impl RuleEntry {
    /// Describes a rule.
    #[must_use]
    pub fn new(rule: &'static Rule) -> Self {
        Self {
            meta: &rule.meta,
            scope: rule.scope(),
        }
    }
}

/// Metadata of all registered rules, in registry order.
#[must_use]
pub fn rule_entries() -> Vec<RuleEntry> {
    REGISTRY.iter().copied().map(RuleEntry::new).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Linter, RelPath, SourceDocument};

    #[test]
    fn report_output_has_envelope_and_flattened_report() {
        let linter = Linter::new(Config::default()).expect("valid");
        let report = linter.check_document(SourceDocument::new(
            RelPath::new("docs/decisions/0001-x.md").expect("path"),
            "# X\n",
        ));
        let value = serde_json::to_value(ReportOutput::new(&report, Severity::Warning, 0))
            .expect("serializable");
        assert_eq!(value["schema_version"], REPORT_SCHEMA_VERSION);
        assert_eq!(value["tool"]["name"], TOOL_NAME);
        assert_eq!(value["summary"]["fail_on"], "warning");
        assert_eq!(
            value["summary"]["errors"].as_u64(),
            Some(report.count_at_least(Severity::Error) as u64)
        );
        assert_eq!(value["documents_checked"], 1);
        assert!(value["diagnostics"].is_array());
    }

    #[test]
    fn rule_entries_cover_registry() {
        assert_eq!(rule_entries().len(), REGISTRY.len());
    }
}
