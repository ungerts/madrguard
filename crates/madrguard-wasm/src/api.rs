//! The binding logic as plain Rust, independent of JavaScript values, so that
//! it can be tested on any host.

use std::collections::BTreeMap;
use std::fmt;

use madrguard_core::formats::{self, ParsedDocument};
use madrguard_core::output::ReportOutput;
use madrguard_core::output::gitlab::GitlabReport;
use madrguard_core::output::sarif::SarifLog;
use madrguard_core::{
    CalendarDate, Config, Fix, Linter, RelPath, Report, Requirements, ResourceOutcome,
    ResourceResults, Severity, SourceDocument, Workspace,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// An error reported to JavaScript callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    /// An error with the given message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Configuration as supplied by a caller: TOML text (the same as
/// `madrguard.toml`) or an object with the same structure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigInput {
    /// TOML text.
    Toml(String),
    /// A deserialized, not yet validated configuration.
    Object(Box<Config>),
}

impl ConfigInput {
    /// Parses and validates the configuration.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TOML or invalid values.
    pub fn into_config(self) -> Result<Config, Error> {
        let config = match self {
            ConfigInput::Toml(text) => Config::from_toml_str(&text),
            ConfigInput::Object(config) => config.validate().map(|()| *config),
        };
        config.map_err(|e| Error::new(format!("invalid configuration: {e}")))
    }
}

impl<'de> Deserialize<'de> for ConfigInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ConfigVisitor;

        impl<'de> Visitor<'de> for ConfigVisitor {
            type Value = ConfigInput;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("TOML configuration text or a configuration object")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(ConfigInput::Toml(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(ConfigInput::Toml(v))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Config::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|config| ConfigInput::Object(Box::new(config)))
            }
        }

        deserializer.deserialize_any(ConfigVisitor)
    }
}

/// A document supplied in memory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentInput {
    /// Project-relative path with `/` separators.
    pub path: RelPath,
    /// Full text.
    pub text: String,
}

impl DocumentInput {
    fn into_source(self) -> SourceDocument {
        SourceDocument::new(self.path, self.text)
    }
}

/// A virtual project supplied in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkspaceInput {
    /// Configuration; the defaults when absent.
    pub config: Option<ConfigInput>,
    /// Documents to check.
    pub targets: Vec<DocumentInput>,
    /// Further documents that links may point to; not checked themselves.
    pub supporting: Vec<DocumentInput>,
    /// Paths of files that exist.
    pub files: Vec<RelPath>,
    /// Paths of directories that exist.
    pub directories: Vec<RelPath>,
    /// Paths known not to exist.
    pub missing: Vec<RelPath>,
    /// Directories whose children are completely known.
    pub listed: Vec<RelPath>,
    /// The current date; checks that depend on it are skipped when absent.
    pub today: Option<CalendarDate>,
}

impl WorkspaceInput {
    fn into_parts(self) -> Result<(Linter, Workspace), Error> {
        let linter = linter(self.config)?;
        let mut workspace = Workspace::new();
        for document in self.targets {
            workspace.add_target(document.into_source());
        }
        for document in self.supporting {
            workspace.add_supporting_document(document.into_source());
        }
        for path in self.files {
            workspace.add_file(path);
        }
        for path in self.directories {
            workspace.add_directory(path);
        }
        for path in self.missing {
            workspace.add_missing(path);
        }
        for path in self.listed {
            workspace.mark_listed(path);
        }
        if let Some(today) = self.today {
            workspace.set_today(today);
        }
        Ok((linter, workspace))
    }
}

/// A report together with the failure threshold of its configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    /// The report.
    pub report: Report,
    /// `lint.fail_on` of the configuration used.
    pub fail_on: Severity,
}

impl CheckResult {
    /// The serializable output, identical in shape to `madrguard check
    /// --format json`.
    #[must_use]
    pub fn output(&self) -> ReportOutput<'_> {
        ReportOutput::new(&self.report, self.fail_on, 0)
    }

    /// The report as a SARIF 2.1.0 log, identical to `madrguard check
    /// --format sarif` except that no root URI is declared: paths stay
    /// relative to `%SRCROOT%`.
    #[must_use]
    pub fn sarif(&self) -> SarifLog {
        SarifLog::new(&self.report, self.fail_on, 0)
    }

    /// The report as a GitLab Code Quality report, like `madrguard check
    /// --format gitlab`, with paths relative to the project root.
    #[must_use]
    pub fn gitlab(&self) -> GitlabReport {
        GitlabReport::new(&self.report, &RelPath::root())
    }
}

/// Result of [`apply_fixes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FixOutput {
    /// The edited text.
    pub text: String,
    /// Number of fixes applied.
    pub applied: usize,
    /// Number of fixes skipped because they overlapped or were out of bounds.
    pub skipped: usize,
}

fn linter(config: Option<ConfigInput>) -> Result<Linter, Error> {
    let config = config.map_or_else(|| Ok(Config::default()), ConfigInput::into_config)?;
    Linter::new(config).map_err(|e| Error::new(format!("invalid configuration: {e}")))
}

/// Checks a single document without project knowledge.
///
/// # Errors
///
/// Returns an error for an invalid path or configuration.
pub fn check_document(
    path: &str,
    text: &str,
    config: Option<ConfigInput>,
) -> Result<CheckResult, Error> {
    let path = RelPath::new(path).map_err(|e| Error::new(format!("invalid path: {e}")))?;
    let linter = linter(config)?;
    let report = linter.check_document(SourceDocument::new(path, text));
    Ok(CheckResult {
        report,
        fail_on: linter.config().lint.fail_on,
    })
}

/// Parses a single document into the format-independent model, without
/// running any rule.
///
/// # Errors
///
/// Returns an error for an invalid path or configuration, and for a file type
/// that is unsupported or not enabled in `files.formats`.
pub fn parse_document(
    path: &str,
    text: &str,
    config: Option<ConfigInput>,
) -> Result<ParsedDocument, Error> {
    let path = RelPath::new(path).map_err(|e| Error::new(format!("invalid path: {e}")))?;
    let linter = linter(config)?;
    let source = SourceDocument::new(path, text);
    let format = formats::detect_enabled(&source, &linter.config().files.formats)
        .map_err(|e| Error::new(e.to_string()))?;
    Ok(formats::parse(&source, format))
}

/// What the engine needs to know about the project before checking.
///
/// # Errors
///
/// Returns an error for an invalid configuration.
pub fn requirements(input: WorkspaceInput) -> Result<Requirements, Error> {
    let (linter, workspace) = input.into_parts()?;
    Ok(linter.requirements(&workspace))
}

/// Checks a virtual project. `resources`, when given, holds the outcomes of
/// external link checks performed by the caller.
///
/// # Errors
///
/// Returns an error for an invalid configuration.
pub fn check_workspace(
    input: WorkspaceInput,
    resources: Option<BTreeMap<String, ResourceOutcome>>,
) -> Result<CheckResult, Error> {
    let (linter, workspace) = input.into_parts()?;
    let resources = match resources {
        Some(outcomes) => {
            let mut results = ResourceResults::enabled();
            for (url, outcome) in outcomes {
                results.insert(url, outcome);
            }
            results
        }
        None => ResourceResults::disabled(),
    };
    Ok(CheckResult {
        report: linter.check_workspace(&workspace, &resources),
        fail_on: linter.config().lint.fail_on,
    })
}

/// Applies fixes from diagnostics to `text`.
#[must_use]
pub fn apply_fixes(text: &str, fixes: &[Fix]) -> FixOutput {
    let result = madrguard_core::apply_fixes(text, fixes);
    FixOutput {
        text: result.text,
        applied: result.applied,
        skipped: result.skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use madrguard_core::output::AdrOutput;

    const INCOMPLETE: &str =
        "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?\n";

    fn ids(report: &Report) -> Vec<&str> {
        report
            .diagnostics
            .iter()
            .map(|d| d.rule_id.as_str())
            .collect()
    }

    fn workspace(value: serde_json::Value) -> WorkspaceInput {
        serde_json::from_value(value).expect("valid workspace input")
    }

    #[test]
    fn checks_a_document_with_default_configuration() {
        let result =
            check_document("docs/decisions/0001-use-postgresql.md", INCOMPLETE, None).expect("ok");
        assert_eq!(ids(&result.report), ["MG103", "MG104"]);
        assert_eq!(result.fail_on, Severity::Warning);
    }

    #[test]
    fn accepts_toml_and_object_configuration_alike() {
        let toml: ConfigInput = serde_json::from_value(serde_json::json!(
            "[lint]\nignore = [\"MG103\"]\nfail_on = \"error\"\n"
        ))
        .expect("string");
        let object: ConfigInput = serde_json::from_value(
            serde_json::json!({ "lint": { "ignore": ["MG103"], "fail_on": "error" } }),
        )
        .expect("object");
        assert_eq!(
            toml.clone().into_config().expect("valid"),
            object.clone().into_config().expect("valid")
        );
        let result =
            check_document("docs/decisions/0001-x.md", INCOMPLETE, Some(object)).expect("ok");
        assert_eq!(ids(&result.report), ["MG104"]);
        assert_eq!(result.fail_on, Severity::Error);
    }

    #[test]
    fn rejects_invalid_configuration_and_paths() {
        let bad_toml = check_document("a.md", "", Some(ConfigInput::Toml("[lint".into())));
        assert!(
            bad_toml
                .expect_err("invalid")
                .message()
                .starts_with("invalid configuration:")
        );

        let unknown_key = serde_json::from_value::<ConfigInput>(serde_json::json!({ "lnt": {} }));
        assert!(
            unknown_key
                .expect_err("unknown key")
                .to_string()
                .contains("unknown field `lnt`")
        );

        let unknown_rule: ConfigInput =
            serde_json::from_value(serde_json::json!({ "lint": { "select": ["NOPE"] } }))
                .expect("structurally valid");
        assert!(check_document("a.md", "", Some(unknown_rule)).is_err());

        let bad_path = check_document("../outside.md", "", None).expect_err("invalid");
        assert!(bad_path.message().starts_with("invalid path:"));

        let bad_input = serde_json::from_value::<WorkspaceInput>(
            serde_json::json!({ "targets": [{ "path": "/abs.md", "text": "" }] }),
        );
        assert!(bad_input.is_err());
    }

    #[test]
    fn two_step_workspace_flow_resolves_local_links() {
        let text = "# Use X\n\n## Context and Problem Statement\n\nSee [the other](0002-y.md).\n";
        let base = serde_json::json!({
            "targets": [{ "path": "docs/decisions/0001-use-x.md", "text": text }],
        });

        let needed = requirements(workspace(base.clone())).expect("ok");
        let wanted = RelPath::new("docs/decisions/0002-y.md").expect("path");
        assert!(needed.paths.contains(&wanted));

        let unknown = check_workspace(workspace(base.clone()), None).expect("ok");
        assert!(
            unknown
                .report
                .skipped
                .iter()
                .any(|s| s.location.path.as_str() == "docs/decisions/0001-use-x.md")
        );

        let mut missing = base.clone();
        missing["missing"] = serde_json::json!(["docs/decisions/0002-y.md"]);
        let broken = check_workspace(workspace(missing), None).expect("ok");

        let mut present = base;
        present["files"] = serde_json::json!(["docs/decisions/0002-y.md"]);
        let fine = check_workspace(workspace(present), None).expect("ok");

        assert_eq!(
            broken.report.diagnostics.len(),
            fine.report.diagnostics.len() + 1
        );
    }

    #[test]
    fn supplied_resource_outcomes_become_diagnostics() {
        let text =
            "# Use X\n\n## Context and Problem Statement\n\nSee <https://example.com/gone>.\n";
        let input = || {
            workspace(serde_json::json!({
                "config": { "links": { "network": true } },
                "targets": [{ "path": "docs/decisions/0001-use-x.md", "text": text }],
            }))
        };
        let needed = requirements(input()).expect("ok");
        assert!(needed.urls.contains("https://example.com/gone"));

        let outcomes: BTreeMap<String, ResourceOutcome> =
            serde_json::from_value(serde_json::json!({
                "https://example.com/gone": { "outcome": "invalid", "reason": "HTTP 404" }
            }))
            .expect("outcomes");
        let checked = check_workspace(input(), Some(outcomes)).expect("ok");
        let unchecked = check_workspace(input(), None).expect("ok");
        assert_eq!(
            checked.report.diagnostics.len(),
            unchecked.report.diagnostics.len() + 1
        );
    }

    #[test]
    fn applies_fixes_from_a_report() {
        let text = "# Use X\n\n## Context and Problem Statement\n\nWhich?   \n";
        let result = check_document("docs/decisions/0001-use-x.md", text, None).expect("ok");
        let fixes: Vec<Fix> = result
            .report
            .diagnostics
            .iter()
            .filter_map(|d| d.fix.clone())
            .collect();
        assert!(!fixes.is_empty(), "expected a fixable diagnostic");
        let fixed = apply_fixes(text, &fixes);
        assert_eq!(fixed.applied, fixes.len());
        assert_ne!(fixed.text, text);
    }

    #[test]
    fn output_matches_the_cli_envelope() {
        let result = check_document("docs/decisions/0001-x.md", INCOMPLETE, None).expect("ok");
        let value = serde_json::to_value(result.output()).expect("serializable");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["tool"]["name"], "madrguard");
        assert_eq!(value["summary"]["fixes_applied"], 0);
        assert_eq!(value["diagnostics"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn parses_a_document_into_the_model() {
        let text = "# Use X\n\n## Considered Options\n\n* Y\n* X as a service\n\n## Decision Outcome\n\nChosen option: \"X\", because fast.\n\n## Pros and Cons of the Options\n\n### X as a service\n\n* Good, because fast\n";
        let parsed = parse_document("docs/decisions/0001-use-x.md", text, None).expect("ok");
        let value = serde_json::to_value(AdrOutput::new(&parsed)).expect("serializable");
        assert_eq!(value["complete"], true);
        assert_eq!(value["chosen_option"], 1);
        assert_eq!(value["adr"]["id"]["digits"], "0001");
        let options = &value["adr"]["considered_options"]["options"];
        assert_eq!(options[1]["arguments"][0]["kind"], "positive");
        assert_eq!(options[0]["arguments"], serde_json::json!([]));
    }

    #[test]
    fn parsing_respects_enabled_formats() {
        let error = parse_document("a/0001-x.yaml", "title: X\n", None).expect_err("not enabled");
        assert!(error.message().contains("files.formats"));
        let config =
            ConfigInput::Toml("[files]\nformats = [\"yadr\"]\ninclude = [\"a/*.yaml\"]\n".into());
        let parsed = parse_document("a/0001-x.yaml", "title: [X\n", Some(config)).expect("ok");
        assert!(!parsed.complete);
    }

    #[test]
    fn due_reviews_need_the_current_date() {
        let input = |today: serde_json::Value| {
            workspace(serde_json::json!({
                "config": "[lint]\nselect = [\"MG207\"]\n",
                "targets": [{
                    "path": "adr/0001-x.md",
                    "text": "---\nreview-date: 2025-06-01\n---\n\n# X\n",
                }],
                "today": today,
            }))
        };
        let result = check_workspace(input("2025-06-01".into()), None).expect("ok");
        assert_eq!(ids(&result.report), ["MG207"]);
        let result = check_workspace(input(serde_json::Value::Null), None).expect("ok");
        assert!(result.report.diagnostics.is_empty());
        assert_eq!(result.report.skipped.len(), 1);
        let invalid = serde_json::json!({ "today": "01.06.2025" });
        assert!(serde_json::from_value::<WorkspaceInput>(invalid).is_err());
    }

    #[test]
    fn metadata_policies_work_in_both_configuration_forms() {
        let toml = r#"
[[metadata.fields]]
name = "ticket"
required = true
pattern = "[A-Z]+-[0-9]+"
"#;
        let object = serde_json::json!({ "metadata": { "fields": [
            { "name": "ticket", "required": true, "pattern": "[A-Z]+-[0-9]+" },
        ] } });
        let text = "---\nticket: none\n---\n\n# X\n";
        for config in [
            ConfigInput::Toml(toml.into()),
            serde_json::from_value(object).expect("config"),
        ] {
            let check = |text: &str| {
                let result = check_document("adr/0001-x.md", text, Some(config.clone()));
                let report = result.expect("ok").report;
                ids(&report)
                    .iter()
                    .any(|id| *id == "MG208" || *id == "MG209")
            };
            assert!(check(text) && check("# X\n"));
            assert!(!check(&text.replace("none", "ARCH-1")));
        }
    }

    #[test]
    fn gitlab_maps_the_same_report() {
        let result = check_document("docs/decisions/0001-x.md", INCOMPLETE, None).expect("ok");
        let value = serde_json::to_value(result.gitlab()).expect("serializable");
        let issues = value.as_array().expect("array");
        assert_eq!(issues.len(), result.report.diagnostics.len());
        for (issue, id) in issues.iter().zip(ids(&result.report)) {
            let name = issue["check_name"].as_str().expect("name");
            assert!(name.starts_with(id), "{name}");
            assert_eq!(issue["location"]["path"], "docs/decisions/0001-x.md");
        }
    }

    #[test]
    fn sarif_maps_the_same_report() {
        let result = check_document("docs/decisions/0001-x.md", INCOMPLETE, None).expect("ok");
        let value = serde_json::to_value(result.sarif()).expect("serializable");
        assert_eq!(value["version"], "2.1.0");
        let run = &value["runs"][0];
        assert!(run.get("originalUriBaseIds").is_none());
        let rule_ids: Vec<&str> = run["results"]
            .as_array()
            .expect("results")
            .iter()
            .map(|r| r["ruleId"].as_str().expect("id"))
            .collect();
        assert_eq!(rule_ids, ids(&result.report));
        assert_eq!(
            run["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "docs/decisions/0001-x.md"
        );
    }
}
