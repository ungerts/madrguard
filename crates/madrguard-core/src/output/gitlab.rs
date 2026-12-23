//! GitLab Code Quality output.
//!
//! [`GitlabReport`] maps a [`Report`] to the JSON array that GitLab reads as a
//! `codequality` report artifact, a subset of the CodeClimate issue format. It
//! is an additional view like [`super::sarif`]: the [`Report`] remains the
//! internal model, and the JSON report schema is unaffected.
//!
//! The mapping:
//!
//! * every diagnostic becomes one issue (`error` → `major`, `warning` →
//!   `minor`, `info` → `info`); only fields that GitLab processes are written;
//! * a diagnostic about a whole file is placed on line 1, because GitLab
//!   requires a line;
//! * skipped checks and operational failures are left out, because the format
//!   can only express violations. Callers must report failures otherwise.
//!
//! GitLab compares fingerprints between branches to tell new from resolved
//! findings. A fingerprint therefore depends on the path, rule and message,
//! but not on the position, so that moving a finding does not make it new.
//! Identical findings in one file are told apart by a running number. The
//! algorithm must stay stable: changing it makes all findings look new once.

use std::collections::HashMap;

use serde::Serialize;

use crate::diagnostics::{Diagnostic, Report, Severity};
use crate::source::RelPath;

/// A GitLab Code Quality report, ready for serialization as a JSON array.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct GitlabReport {
    issues: Vec<Issue>,
}

impl GitlabReport {
    /// Maps a report. GitLab expects paths relative to the repository, so
    /// `project_dir` is the project root's path within the repository
    /// ([`RelPath::root`] if they are the same directory).
    #[must_use]
    pub fn new(report: &Report, project_dir: &RelPath) -> Self {
        let mut seen: HashMap<(&RelPath, &str, &str), usize> = HashMap::new();
        let issues = report
            .diagnostics
            .iter()
            .map(|d| {
                let count = seen
                    .entry((&d.location.path, &d.rule_id, &d.message))
                    .or_default();
                let occurrence = *count;
                *count += 1;
                issue(d, project_dir, occurrence)
            })
            .collect();
        Self { issues }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Issue {
    description: String,
    check_name: String,
    fingerprint: String,
    severity: &'static str,
    location: IssueLocation,
}

#[derive(Debug, Clone, Serialize)]
struct IssueLocation {
    path: String,
    lines: Lines,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct Lines {
    begin: usize,
}

fn issue(diagnostic: &Diagnostic, project_dir: &RelPath, occurrence: usize) -> Issue {
    let location = &diagnostic.location;
    let path = if project_dir.is_root() {
        location.path.to_string()
    } else {
        format!("{project_dir}/{}", location.path)
    };
    Issue {
        description: diagnostic.message.clone(),
        check_name: format!("{} {}", diagnostic.rule_id, diagnostic.rule_name),
        fingerprint: fingerprint(&[
            &path,
            &diagnostic.rule_id,
            &diagnostic.message,
            &occurrence.to_string(),
        ]),
        severity: match diagnostic.severity {
            Severity::Error => "major",
            Severity::Warning => "minor",
            Severity::Info => "info",
        },
        location: IssueLocation {
            path,
            lines: Lines {
                begin: location.start.map_or(1, |start| start.line),
            },
        },
    }
}

/// Hash of the parts, each terminated by a NUL byte so that their boundaries
/// count, as lowercase hexadecimal digits.
fn fingerprint(parts: &[&str]) -> String {
    let bytes = parts.iter().flat_map(|part| part.bytes().chain([0]));
    format!("{:032x}", fnv1a_128(bytes))
}

/// The 128-bit FNV-1a hash.
fn fnv1a_128(bytes: impl Iterator<Item = u8>) -> u128 {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    bytes.fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u128::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::diagnostics::{Location, OperationalFailure, SkippedCheck};
    use crate::source::{LineCol, Span};

    fn path(p: &str) -> RelPath {
        RelPath::new(p).expect("path")
    }

    fn diagnostic(severity: Severity, line: usize) -> Diagnostic {
        Diagnostic {
            rule_id: "MG101".into(),
            rule_name: "missing-title".into(),
            severity,
            message: "something is wrong".into(),
            location: Location {
                path: path("docs/0001-x.md"),
                span: Some(Span::new(line, line)),
                start: Some(LineCol { line, column: 3 }),
                end: Some(LineCol { line, column: 3 }),
            },
            related: Vec::new(),
            explanation: None,
            help: None,
            fix: None,
        }
    }

    fn issues(diagnostics: Vec<Diagnostic>, project_dir: &RelPath) -> Vec<Value> {
        let report = Report {
            diagnostics,
            ..Report::default()
        };
        match serde_json::to_value(GitlabReport::new(&report, project_dir)) {
            Ok(Value::Array(issues)) => issues,
            other => panic!("not an array: {other:?}"),
        }
    }

    #[test]
    fn maps_exactly_the_fields_gitlab_reads() {
        let issues = issues(vec![diagnostic(Severity::Error, 7)], &RelPath::root());
        // The literal fingerprint pins the algorithm; see the module docs
        // before changing it.
        assert_eq!(
            issues,
            [json!({
                "description": "something is wrong",
                "check_name": "MG101 missing-title",
                "fingerprint": "68bab57ce5aee83e3859c57d2980f92f",
                "severity": "major",
                "location": { "path": "docs/0001-x.md", "lines": { "begin": 7 } },
            })]
        );
    }

    #[test]
    fn hash_is_fnv1a_128() {
        // Published test vector.
        assert_eq!(
            fnv1a_128("a".bytes()),
            0xd228_cb69_6f1a_8caf_7891_2b70_4e4a_8964
        );
    }

    #[test]
    fn maps_severities() {
        for (severity, expected) in [
            (Severity::Error, "major"),
            (Severity::Warning, "minor"),
            (Severity::Info, "info"),
        ] {
            let issues = issues(vec![diagnostic(severity, 1)], &RelPath::root());
            assert_eq!(issues[0]["severity"], expected);
        }
    }

    #[test]
    fn fingerprints_ignore_positions_but_are_unique() {
        let root = RelPath::root();
        let before = issues(
            vec![
                diagnostic(Severity::Error, 1),
                diagnostic(Severity::Error, 5),
            ],
            &root,
        );
        let after = issues(
            vec![
                diagnostic(Severity::Error, 11),
                diagnostic(Severity::Error, 15),
            ],
            &root,
        );
        assert_ne!(before[0]["fingerprint"], before[1]["fingerprint"]);
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a["fingerprint"], b["fingerprint"]);
            assert_ne!(a["location"], b["location"]);
        }

        let mut other = diagnostic(Severity::Error, 1);
        other.rule_id = "MG102".into();
        assert_ne!(
            issues(vec![other], &root)[0]["fingerprint"],
            before[0]["fingerprint"]
        );
    }

    #[test]
    fn paths_are_relative_to_the_repository() {
        let d = || vec![diagnostic(Severity::Error, 1)];
        let nested = issues(d(), &path("services/shop"));
        assert_eq!(
            nested[0]["location"]["path"],
            "services/shop/docs/0001-x.md"
        );
        // Equal files of two projects in one repository stay distinct.
        assert_ne!(
            nested[0]["fingerprint"],
            issues(d(), &RelPath::root())[0]["fingerprint"]
        );
    }

    #[test]
    fn whole_file_findings_are_on_line_one() {
        let mut d = diagnostic(Severity::Error, 4);
        d.location = Location::file(path("docs/0001-x.md"));
        let issues = issues(vec![d], &RelPath::root());
        assert_eq!(issues[0]["location"]["lines"]["begin"], 1);
    }

    #[test]
    fn skipped_checks_and_failures_are_not_issues() {
        let report = Report {
            skipped: vec![SkippedCheck {
                rule_id: "MG305".into(),
                rule_name: "broken-external-link".into(),
                location: Location::file(path("a.md")),
                reason: "disabled".into(),
            }],
            failures: vec![OperationalFailure {
                path: None,
                message: "unreadable".into(),
            }],
            ..Report::default()
        };
        let value = serde_json::to_value(GitlabReport::new(&report, &RelPath::root()));
        assert_eq!(value.expect("serializable"), json!([]));
    }
}
