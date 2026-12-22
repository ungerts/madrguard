//! SARIF 2.1.0 output.
//!
//! [`SarifLog`] maps a [`Report`] to the Static Analysis Results Interchange
//! Format (SARIF) 2.1.0, which code scanning services and IDEs consume. It is
//! an additional, standardized view: the [`Report`] remains the internal
//! model, and the JSON report schema is unaffected.
//!
//! The mapping:
//!
//! * every registered rule becomes a `reportingDescriptor` in
//!   `tool.driver.rules`, in registry order, so a rule's `ruleIndex` does not
//!   depend on the configuration;
//! * diagnostics become `results` (`error` → `error`, `warning` → `warning`,
//!   `info` → `note`), with related locations and fixes;
//! * skipped checks become `note` notifications in
//!   `invocations[0].toolExecutionNotifications`, never results, because
//!   they are neither passes nor violations;
//! * operational failures become `error` notifications and make
//!   `executionSuccessful` false;
//! * the summary goes to `run.properties`, because SARIF has no field for it.
//!
//! Paths are percent-encoded, project-relative URIs against the base
//! [`SRCROOT`], which callers may resolve with [`SarifLog::with_root_uri`].
//! Columns count Unicode code points, as the report's do (`columnKind`);
//! `byteOffset` and `byteLength` give the exact UTF-8 span. Results carry no
//! `partialFingerprints`; consumers such as GitHub code scanning compute
//! their own.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    RULES_DOCUMENTATION_URI, ReportOutput, Summary, TOOL_INFORMATION_URI, TOOL_NAME, TOOL_VERSION,
};
use crate::diagnostics::{Diagnostic, Fix, Location, Report, Severity};
use crate::rules::{Formats, REGISTRY, RuleMeta};
use crate::source::RelPath;

/// The SARIF version produced.
pub const SARIF_VERSION: &str = "2.1.0";

/// The JSON schema of SARIF 2.1.0, referenced by `$schema`.
pub const SARIF_SCHEMA_URI: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";

/// The URI base ID that all artifact locations are relative to: the project
/// root.
pub const SRCROOT: &str = "%SRCROOT%";

/// A SARIF 2.1.0 log with one run, ready for serialization.
#[derive(Debug, Clone, Serialize)]
pub struct SarifLog {
    #[serde(rename = "$schema")]
    schema: &'static str,
    version: &'static str,
    runs: Vec<Run>,
}

impl SarifLog {
    /// Maps a report. `fail_on` and `fixes_applied` only end up in the run's
    /// summary properties, as in [`ReportOutput`].
    #[must_use]
    pub fn new(report: &Report, fail_on: Severity, fixes_applied: usize) -> Self {
        let summary = ReportOutput::new(report, fail_on, fixes_applied).summary;
        let notifications = report
            .skipped
            .iter()
            .map(|skip| Notification {
                level: "note",
                message: Message::new(format!("Check skipped: {}", skip.reason)),
                locations: vec![location(&skip.location, None, None)],
                associated_rule: Some(RuleReference {
                    id: skip.rule_id.clone(),
                    index: rule_index(&skip.rule_id),
                }),
            })
            .chain(report.failures.iter().map(|failure| {
                Notification {
                    level: "error",
                    message: Message::new(failure.message.clone()),
                    locations: failure
                        .path
                        .iter()
                        .map(|path| location(&Location::file(path.clone()), None, None))
                        .collect(),
                    associated_rule: None,
                }
            }))
            .collect();
        let run = Run {
            tool: Tool {
                driver: Driver {
                    name: TOOL_NAME,
                    version: TOOL_VERSION,
                    semantic_version: TOOL_VERSION,
                    information_uri: TOOL_INFORMATION_URI,
                    rules: REGISTRY.iter().map(|rule| descriptor(&rule.meta)).collect(),
                },
            },
            invocations: vec![Invocation {
                execution_successful: report.failures.is_empty(),
                tool_execution_notifications: notifications,
            }],
            original_uri_base_ids: BTreeMap::new(),
            results: report.diagnostics.iter().map(result).collect(),
            column_kind: "unicodeCodePoints",
            properties: RunProperties {
                summary,
                documents_checked: report.documents_checked,
            },
        };
        Self {
            schema: SARIF_SCHEMA_URI,
            version: SARIF_VERSION,
            runs: vec![run],
        }
    }

    /// Declares the absolute URI of the project root (such as
    /// `file:///home/me/project/`) as the value of [`SRCROOT`]. A missing
    /// trailing `/` is added, as SARIF requires. Without it the log contains
    /// no absolute paths and consumers resolve [`SRCROOT`] themselves.
    #[must_use]
    pub fn with_root_uri(mut self, uri: impl Into<String>) -> Self {
        let mut uri = uri.into();
        if !uri.ends_with('/') {
            uri.push('/');
        }
        for run in &mut self.runs {
            run.original_uri_base_ids.insert(
                SRCROOT,
                ArtifactLocation {
                    uri: uri.clone(),
                    uri_base_id: None,
                },
            );
        }
        self
    }
}

/// Percent-encodes a `/`-separated path for use in a URI: everything except
/// unreserved characters (`A-Z a-z 0-9 - . _ ~`) and `/` is encoded as UTF-8
/// bytes, so the result is also a valid relative reference.
#[must_use]
pub fn encode_uri_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    tool: Tool,
    invocations: Vec<Invocation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    original_uri_base_ids: BTreeMap<&'static str, ArtifactLocation>,
    results: Vec<SarifResult>,
    column_kind: &'static str,
    properties: RunProperties,
}

#[derive(Debug, Clone, Serialize)]
struct RunProperties {
    summary: Summary,
    documents_checked: usize,
}

#[derive(Debug, Clone, Serialize)]
struct Tool {
    driver: Driver,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Driver {
    name: &'static str,
    version: &'static str,
    semantic_version: &'static str,
    information_uri: &'static str,
    rules: Vec<ReportingDescriptor>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportingDescriptor {
    id: &'static str,
    name: &'static str,
    short_description: StaticMessage,
    full_description: StaticMessage,
    help: StaticMessage,
    help_uri: String,
    default_configuration: Configuration,
    properties: DescriptorProperties,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct StaticMessage {
    text: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct Configuration {
    level: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DescriptorProperties {
    tags: Vec<&'static str>,
    fixable: bool,
    requires_network: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Invocation {
    execution_successful: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_execution_notifications: Vec<Notification>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Notification {
    level: &'static str,
    message: Message,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    locations: Vec<SarifLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    associated_rule: Option<RuleReference>,
}

#[derive(Debug, Clone, Serialize)]
struct RuleReference {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    rule_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    rule_index: Option<usize>,
    level: &'static str,
    message: Message,
    locations: Vec<SarifLocation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    related_locations: Vec<SarifLocation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fixes: Vec<SarifFix>,
}

#[derive(Debug, Clone, Serialize)]
struct Message {
    text: String,
}

impl Message {
    fn new(text: String) -> Self {
        Self { text }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<usize>,
    physical_location: PhysicalLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<Message>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PhysicalLocation {
    artifact_location: ArtifactLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<Region>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactLocation {
    uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    uri_base_id: Option<&'static str>,
}

impl ArtifactLocation {
    fn of(path: &RelPath) -> Self {
        let uri = if path.is_root() {
            "./".to_owned()
        } else {
            encode_uri_path(path.as_str())
        };
        Self {
            uri,
            uri_base_id: Some(SRCROOT),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Region {
    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    byte_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    byte_length: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifFix {
    description: Message,
    artifact_changes: Vec<ArtifactChange>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactChange {
    artifact_location: ArtifactLocation,
    replacements: Vec<Replacement>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Replacement {
    deleted_region: Region,
    #[serde(skip_serializing_if = "Option::is_none")]
    inserted_content: Option<Message>,
}

fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "note",
    }
}

fn rule_index(id: &str) -> Option<usize> {
    REGISTRY.iter().position(|rule| rule.meta.id == id)
}

fn descriptor(meta: &'static RuleMeta) -> ReportingDescriptor {
    let mut tags = vec![meta.category.as_str()];
    if let Formats::Only(formats) = meta.formats {
        tags.extend(formats.iter().map(|f| f.as_str()));
    }
    ReportingDescriptor {
        id: meta.id,
        name: meta.name,
        short_description: StaticMessage { text: meta.summary },
        full_description: StaticMessage {
            text: meta.description,
        },
        help: StaticMessage {
            text: meta.rationale,
        },
        help_uri: format!(
            "{RULES_DOCUMENTATION_URI}#{}-{}",
            meta.id.to_ascii_lowercase(),
            meta.name
        ),
        default_configuration: Configuration {
            level: level(meta.default_severity),
        },
        properties: DescriptorProperties {
            tags,
            fixable: meta.fixable,
            requires_network: meta.requires_network,
        },
    }
}

fn region(location: &Location) -> Option<Region> {
    let region = Region {
        start_line: location.start.map(|p| p.line),
        start_column: location.start.map(|p| p.column),
        end_line: location.end.map(|p| p.line),
        end_column: location.end.map(|p| p.column),
        byte_offset: location.span.map(|s| s.start),
        byte_length: location.span.map(|s| s.len()),
    };
    (region != Region::default()).then_some(region)
}

fn location(location: &Location, id: Option<usize>, message: Option<&str>) -> SarifLocation {
    SarifLocation {
        id,
        physical_location: PhysicalLocation {
            artifact_location: ArtifactLocation::of(&location.path),
            region: region(location),
        },
        message: message.map(|m| Message::new(m.to_owned())),
    }
}

fn result(diagnostic: &Diagnostic) -> SarifResult {
    let mut text = diagnostic.message.clone();
    if let Some(explanation) = &diagnostic.explanation {
        text.push_str("\n\n");
        text.push_str(explanation);
    }
    if let Some(help) = &diagnostic.help {
        text.push_str("\n\nhelp: ");
        text.push_str(help);
    }
    SarifResult {
        rule_id: diagnostic.rule_id.clone(),
        rule_index: rule_index(&diagnostic.rule_id),
        level: level(diagnostic.severity),
        message: Message::new(text),
        locations: vec![location(&diagnostic.location, None, None)],
        related_locations: diagnostic
            .related
            .iter()
            .enumerate()
            .map(|(i, r)| location(&r.location, Some(i + 1), Some(&r.message)))
            .collect(),
        fixes: diagnostic
            .fix
            .iter()
            .map(|f| fix(f, &diagnostic.location.path))
            .collect(),
    }
}

fn fix(fix: &Fix, path: &RelPath) -> SarifFix {
    SarifFix {
        description: Message::new(fix.description.clone()),
        artifact_changes: vec![ArtifactChange {
            artifact_location: ArtifactLocation::of(path),
            replacements: fix
                .edits
                .iter()
                .map(|edit| Replacement {
                    deleted_region: Region {
                        byte_offset: Some(edit.span.start),
                        byte_length: Some(edit.span.len()),
                        ..Region::default()
                    },
                    inserted_content: (!edit.replacement.is_empty())
                        .then(|| Message::new(edit.replacement.clone())),
                })
                .collect(),
        }],
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::diagnostics::{OperationalFailure, RelatedLocation, SkippedCheck};
    use crate::source::{LineCol, Span};
    use crate::{Config, Linter, SourceDocument};

    fn path(p: &str) -> RelPath {
        RelPath::new(p).expect("path")
    }

    fn to_json(log: &SarifLog) -> Value {
        serde_json::to_value(log).expect("serializable")
    }

    fn diagnostic(rule_id: &str, severity: Severity) -> Diagnostic {
        Diagnostic {
            rule_id: rule_id.into(),
            rule_name: "name".into(),
            severity,
            message: "something is wrong".into(),
            location: Location {
                path: path("docs/decisions/0001-x.md"),
                span: Some(Span::new(10, 14)),
                start: Some(LineCol { line: 2, column: 3 }),
                end: Some(LineCol { line: 2, column: 7 }),
            },
            related: Vec::new(),
            explanation: None,
            help: None,
            fix: None,
        }
    }

    fn report(diagnostics: Vec<Diagnostic>) -> Report {
        Report {
            diagnostics,
            documents_checked: 1,
            ..Report::default()
        }
    }

    #[test]
    fn log_has_version_schema_tool_and_all_rules() {
        let value = to_json(&SarifLog::new(&Report::default(), Severity::Warning, 0));
        assert_eq!(value["version"], "2.1.0");
        assert_eq!(value["$schema"], SARIF_SCHEMA_URI);
        let run = &value["runs"][0];
        assert_eq!(run["columnKind"], "unicodeCodePoints");
        let driver = &run["tool"]["driver"];
        assert_eq!(driver["name"], TOOL_NAME);
        assert_eq!(driver["version"], TOOL_VERSION);
        let rules = driver["rules"].as_array().expect("rules");
        assert_eq!(rules.len(), REGISTRY.len());
        let first = &REGISTRY[0].meta;
        assert_eq!(rules[0]["id"], first.id);
        assert_eq!(rules[0]["shortDescription"]["text"], first.summary);
        assert_eq!(
            rules[0]["defaultConfiguration"]["level"],
            level(first.default_severity)
        );
        assert_eq!(
            rules[0]["helpUri"],
            format!("{RULES_DOCUMENTATION_URI}#mg101-missing-title")
        );
        assert_eq!(run["invocations"][0]["executionSuccessful"], true);
        assert!(run["results"].as_array().expect("results").is_empty());
        assert!(run.get("originalUriBaseIds").is_none());
    }

    #[test]
    fn severities_map_to_levels() {
        let id = REGISTRY[0].meta.id;
        let log = SarifLog::new(
            &report(vec![
                diagnostic(id, Severity::Error),
                diagnostic(id, Severity::Warning),
                diagnostic(id, Severity::Info),
            ]),
            Severity::Warning,
            0,
        );
        let levels: Vec<Value> = to_json(&log)["runs"][0]["results"]
            .as_array()
            .expect("results")
            .iter()
            .map(|r| r["level"].clone())
            .collect();
        assert_eq!(levels, [json!("error"), json!("warning"), json!("note")]);
    }

    #[test]
    fn result_has_rule_index_region_and_message() {
        let id = REGISTRY[2].meta.id;
        let mut d = diagnostic(id, Severity::Warning);
        d.explanation = Some("Because.".into());
        d.help = Some("Do this.".into());
        let value = to_json(&SarifLog::new(&report(vec![d]), Severity::Warning, 0));
        let result = &value["runs"][0]["results"][0];
        assert_eq!(result["ruleId"], id);
        assert_eq!(result["ruleIndex"], 2);
        assert_eq!(
            result["message"]["text"],
            "something is wrong\n\nBecause.\n\nhelp: Do this."
        );
        assert_eq!(
            result["locations"][0]["physicalLocation"],
            json!({
                "artifactLocation": { "uri": "docs/decisions/0001-x.md", "uriBaseId": "%SRCROOT%" },
                "region": {
                    "startLine": 2, "startColumn": 3, "endLine": 2, "endColumn": 7,
                    "byteOffset": 10, "byteLength": 4
                }
            })
        );
    }

    #[test]
    fn whole_file_locations_have_no_region_and_unknown_rules_no_index() {
        let mut d = diagnostic("MG999", Severity::Error);
        d.location = Location::file(path("docs/decisions"));
        let value = to_json(&SarifLog::new(&report(vec![d]), Severity::Warning, 0));
        let result = &value["runs"][0]["results"][0];
        assert!(result.get("ruleIndex").is_none());
        assert!(
            result["locations"][0]["physicalLocation"]
                .get("region")
                .is_none()
        );
    }

    #[test]
    fn uris_are_percent_encoded() {
        assert_eq!(
            encode_uri_path("docs/my decisions/0001-ä#1%.md"),
            "docs/my%20decisions/0001-%C3%A4%231%25.md"
        );
        assert_eq!(encode_uri_path("a:b\\c"), "a%3Ab%5Cc");
        assert_eq!(ArtifactLocation::of(&RelPath::root()).uri, "./");
    }

    #[test]
    fn related_locations_and_fixes_are_mapped() {
        let id = REGISTRY[0].meta.id;
        let mut d = diagnostic(id, Severity::Warning);
        d.related = vec![RelatedLocation {
            location: Location::file(path("docs/decisions/0002-y.md")),
            message: "first defined here".into(),
        }];
        d.fix = Some(Fix {
            description: "normalize".into(),
            edits: vec![
                crate::TextEdit {
                    span: Span::new(10, 11),
                    replacement: "*".into(),
                },
                crate::TextEdit {
                    span: Span::new(20, 23),
                    replacement: String::new(),
                },
            ],
        });
        let value = to_json(&SarifLog::new(&report(vec![d]), Severity::Warning, 0));
        let result = &value["runs"][0]["results"][0];
        assert_eq!(
            result["relatedLocations"],
            json!([{
                "id": 1,
                "physicalLocation": {
                    "artifactLocation": { "uri": "docs/decisions/0002-y.md", "uriBaseId": "%SRCROOT%" }
                },
                "message": { "text": "first defined here" }
            }])
        );
        assert_eq!(
            result["fixes"],
            json!([{
                "description": { "text": "normalize" },
                "artifactChanges": [{
                    "artifactLocation": { "uri": "docs/decisions/0001-x.md", "uriBaseId": "%SRCROOT%" },
                    "replacements": [
                        { "deletedRegion": { "byteOffset": 10, "byteLength": 1 }, "insertedContent": { "text": "*" } },
                        { "deletedRegion": { "byteOffset": 20, "byteLength": 3 } }
                    ]
                }]
            }])
        );
    }

    #[test]
    fn skipped_checks_and_failures_are_notifications_not_results() {
        let id = REGISTRY[0].meta.id;
        let report = Report {
            skipped: vec![SkippedCheck {
                rule_id: id.into(),
                rule_name: "name".into(),
                location: Location::file(path("docs/decisions/0001-x.md")),
                reason: "target unknown".into(),
            }],
            failures: vec![
                OperationalFailure {
                    path: Some(path("docs/decisions/0002-y.txt")),
                    message: "unsupported format".into(),
                },
                OperationalFailure {
                    path: None,
                    message: "general".into(),
                },
            ],
            ..Report::default()
        };
        let value = to_json(&SarifLog::new(&report, Severity::Warning, 0));
        let run = &value["runs"][0];
        assert!(run["results"].as_array().expect("results").is_empty());
        let invocation = &run["invocations"][0];
        assert_eq!(invocation["executionSuccessful"], false);
        let notes = invocation["toolExecutionNotifications"]
            .as_array()
            .expect("notifications");
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["level"], "note");
        assert_eq!(notes[0]["message"]["text"], "Check skipped: target unknown");
        assert_eq!(notes[0]["associatedRule"], json!({ "id": id, "index": 0 }));
        assert_eq!(notes[1]["level"], "error");
        assert_eq!(
            notes[1]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "docs/decisions/0002-y.txt"
        );
        assert!(notes[2].get("locations").is_none());
        assert_eq!(run["properties"]["summary"]["failures"], 2);
        assert_eq!(run["properties"]["summary"]["skipped"], 1);
    }

    #[test]
    fn root_uri_declares_srcroot() {
        let log = SarifLog::new(&Report::default(), Severity::Error, 3)
            .with_root_uri("file:///home/me/project");
        let value = to_json(&log);
        let run = &value["runs"][0];
        assert_eq!(
            run["originalUriBaseIds"],
            json!({ "%SRCROOT%": { "uri": "file:///home/me/project/" } })
        );
        assert_eq!(run["properties"]["summary"]["fail_on"], "error");
        assert_eq!(run["properties"]["summary"]["fixes_applied"], 3);
    }

    #[test]
    fn real_report_round_trips_through_json() {
        let linter = Linter::new(Config::default()).expect("valid");
        let report = linter.check_document(SourceDocument::new(
            path("docs/decisions/0001-x.md"),
            "# X\n",
        ));
        let value = to_json(&SarifLog::new(&report, Severity::Warning, 0));
        let results = value["runs"][0]["results"].as_array().expect("results");
        assert_eq!(results.len(), report.diagnostics.len());
        for (result, d) in results.iter().zip(&report.diagnostics) {
            assert_eq!(result["ruleId"], d.rule_id.as_str());
            let index = result["ruleIndex"].as_u64().expect("known rule") as usize;
            assert_eq!(REGISTRY[index].meta.id, d.rule_id);
        }
        assert_eq!(value["runs"][0]["properties"]["documents_checked"], 1);
    }
}
