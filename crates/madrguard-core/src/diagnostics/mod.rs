//! Structured, serializable analysis results.
//!
//! The model distinguishes three kinds of outcome:
//!
//! * [`Diagnostic`]: a lint violation found by a rule;
//! * [`SkippedCheck`]: a check that could not be performed (for example an
//!   unverifiable link) and is therefore neither passed nor failed;
//! * [`OperationalFailure`]: an input that could not be analyzed at all.
//!
//! Nothing here depends on a renderer.

mod fix;

pub use fix::{Fix, FixResult, SelectedEdits, TextEdit, apply_fixes, select_edits};

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::source::{LineCol, RelPath, Span};

/// Diagnostic severity, ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Informational.
    Info,
    /// A likely problem.
    Warning,
    /// A definite violation.
    Error,
}

impl Severity {
    /// Lowercase name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Severity {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "info" => Ok(Severity::Info),
            "warning" | "warn" => Ok(Severity::Warning),
            "error" => Ok(Severity::Error),
            other => Err(format!(
                "invalid severity `{other}` (expected `error`, `warning` or `info`)"
            )),
        }
    }
}

/// A location in a project file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Location {
    /// Project-relative path.
    pub path: RelPath,
    /// Byte range, if the finding refers to part of a text file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    /// 1-based start position derived from `span`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<LineCol>,
    /// 1-based end position derived from `span` (exclusive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<LineCol>,
}

impl Location {
    /// A location that refers to a whole file.
    #[must_use]
    pub fn file(path: RelPath) -> Self {
        Self {
            path,
            span: None,
            start: None,
            end: None,
        }
    }
}

/// A secondary location with an explanation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedLocation {
    /// Where.
    pub location: Location,
    /// Why it is relevant.
    pub message: String,
}

/// A lint violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Stable rule identifier such as `MG101`.
    pub rule_id: String,
    /// Human-readable rule name such as `missing-title`.
    pub rule_name: String,
    /// Effective severity after configuration.
    pub severity: Severity,
    /// What is wrong.
    pub message: String,
    /// Primary location.
    pub location: Location,
    /// Related locations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<RelatedLocation>,
    /// Additional explanation of the finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    /// How to resolve it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// A safe automatic fix, if one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

/// A check that could not be performed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCheck {
    /// Rule that would have performed the check.
    pub rule_id: String,
    /// Rule name.
    pub rule_name: String,
    /// What could not be checked.
    pub location: Location,
    /// Why it could not be checked.
    pub reason: String,
}

/// An input that could not be analyzed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationalFailure {
    /// The affected file, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<RelPath>,
    /// What went wrong.
    pub message: String,
}

/// The result of an analysis run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Lint violations, deterministically ordered.
    pub diagnostics: Vec<Diagnostic>,
    /// Checks that could not be performed.
    pub skipped: Vec<SkippedCheck>,
    /// Inputs that could not be analyzed.
    pub failures: Vec<OperationalFailure>,
    /// Number of documents analyzed.
    pub documents_checked: usize,
}

impl Report {
    /// Sorts all entries into a canonical order (path, position, rule, message)
    /// and removes exact duplicates.
    pub fn normalize(&mut self) {
        self.diagnostics.sort_by(|a, b| {
            (&a.location, &a.rule_id, &a.message).cmp(&(&b.location, &b.rule_id, &b.message))
        });
        self.diagnostics.dedup();
        self.skipped.sort_by(|a, b| {
            (&a.location, &a.rule_id, &a.reason).cmp(&(&b.location, &b.rule_id, &b.reason))
        });
        self.skipped.dedup();
        self.failures
            .sort_by(|a, b| (&a.path, &a.message).cmp(&(&b.path, &b.message)));
        self.failures.dedup();
    }

    /// Number of diagnostics with at least the given severity.
    #[must_use]
    pub fn count_at_least(&self, threshold: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity >= threshold)
            .count()
    }

    /// Merges another report into this one and re-normalizes.
    pub fn merge(&mut self, other: Report) {
        self.diagnostics.extend(other.diagnostics);
        self.skipped.extend(other.skipped);
        self.failures.extend(other.failures);
        self.documents_checked += other.documents_checked;
        self.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(path: &str, start: usize, rule: &str) -> Diagnostic {
        Diagnostic {
            rule_id: rule.into(),
            rule_name: "x".into(),
            severity: Severity::Error,
            message: "m".into(),
            location: Location {
                path: RelPath::new(path).expect("path"),
                span: Some(Span::empty(start)),
                start: Some(LineCol {
                    line: 1,
                    column: start + 1,
                }),
                end: None,
            },
            related: vec![],
            explanation: None,
            help: None,
            fix: None,
        }
    }

    #[test]
    fn severity_order_and_parse() {
        assert!(Severity::Error > Severity::Warning && Severity::Warning > Severity::Info);
        assert_eq!("WARN".parse::<Severity>(), Ok(Severity::Warning));
        assert!("fatal".parse::<Severity>().is_err());
    }

    #[test]
    fn normalize_orders_deterministically() {
        let mut report = Report {
            diagnostics: vec![
                diag("b.md", 0, "MG1"),
                diag("a.md", 5, "MG2"),
                diag("a.md", 1, "MG3"),
                diag("a.md", 1, "MG3"),
            ],
            ..Report::default()
        };
        report.normalize();
        let order: Vec<_> = report
            .diagnostics
            .iter()
            .map(|d| (d.location.path.as_str().to_owned(), d.rule_id.clone()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("a.md".into(), "MG3".into()),
                ("a.md".into(), "MG2".into()),
                ("b.md".into(), "MG1".into())
            ]
        );
    }

    #[test]
    fn serializes_to_json() {
        let json = serde_json::to_value(diag("a.md", 0, "MG101")).expect("json");
        assert_eq!(json["rule_id"], "MG101");
        assert_eq!(json["severity"], "error");
        assert_eq!(json["location"]["start"]["line"], 1);
        assert!(json.get("fix").is_none());
    }
}
