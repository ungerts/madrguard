//! Uses the crate as another Rust program would. Tests in this directory can only
//! access the supported API. They stop compiling if a part that they use is removed,
//! but they do not use every part.

use madrguard_core::config::{FieldPolicy, FieldType, Pattern, RequiredWhen};
use madrguard_core::input::{ConfigInput, WorkspaceInput};
use madrguard_core::output::gitlab::GitlabReport;
use madrguard_core::output::sarif::SarifLog;
use madrguard_core::output::{AdrOutput, ReportOutput, rule_entries};
use madrguard_core::rules::{self, RuleMeta, Scope};
use madrguard_core::{
    CalendarDate, Config, ConfigError, InputFormat, Linter, RelPath, Report, ResourceOutcome,
    ResourceResults, Severity, SourceDocument, Workspace, apply_fixes, formats,
};
use serde_json::{Value, json};

const ADR: &str = "\
---
status: accepted
---

# Use PostgreSQL

## Context and Problem Statement

Which database? See [the comparison](comparison.md) and <https://example.org/gone>.

## Considered Options

* PostgreSQL
* SQLite

## Decision Outcome

Chosen option: \"PostgreSQL\", because it scales.
";

fn path(path: &str) -> RelPath {
    RelPath::new(path).expect("valid path")
}

fn ids(report: &Report) -> Vec<&str> {
    let ids = report.diagnostics.iter().map(|d| d.rule_id.as_str());
    ids.collect()
}

/// Settings are assigned, because `Config` and its sections can get new ones.
fn config() -> Config {
    let mut when = RequiredWhen::default();
    when.status = vec!["accepted".to_owned()];
    let mut date = FieldPolicy::new("date");
    date.field_type = Some(FieldType::Date);
    date.required_when = Some(when);
    let mut ticket = FieldPolicy::new("ticket");
    ticket.pattern = Some(Pattern::new("[A-Z]+-[0-9]+").expect("valid pattern"));

    let mut config = Config::default();
    config.lint.select = vec!["MG2".to_owned(), "MG3".to_owned()];
    config.lint.fail_on = Severity::Error;
    config.links.network = true;
    config.organization.number_width = 4;
    config.metadata.fields = vec![date, ticket];
    config
        .severity
        .insert("missing-local-target".to_owned(), Severity::Error);
    config
}

#[test]
fn checks_a_workspace_with_the_facts_that_it_requires() {
    let linter = Linter::new(config()).expect("valid configuration");
    let adr = path("docs/decisions/0001-use-postgresql.md");
    let mut workspace = Workspace::new();
    workspace.add_target(SourceDocument::new(adr.clone(), ADR));
    workspace.set_today("2026-12-31".parse::<CalendarDate>().expect("date"));

    let requirements = linter.requirements(&workspace);
    let comparison = path("docs/decisions/comparison.md");
    assert!(requirements.paths.contains(&comparison));
    assert!(requirements.urls.contains("https://example.org/gone"));
    workspace.add_missing(comparison);
    let mut resources = ResourceResults::enabled();
    for url in &requirements.urls {
        let reason = "404".to_owned();
        resources.insert(url.as_str(), ResourceOutcome::Invalid { reason });
    }

    let analysis = linter.analyze(&workspace, &resources);
    assert!(!analysis.all_skipped());
    let report = analysis.report;
    let mut found = ids(&report);
    found.sort_unstable();
    assert_eq!(found, ["MG208", "MG301", "MG305"]);
    let broken = report.diagnostics.iter().find(|d| d.rule_id == "MG301");
    let broken = broken.expect("finding");
    assert_eq!(broken.severity, Severity::Error);
    assert_eq!(broken.location.path, adr);
    assert_eq!(broken.location.start.map(|start| start.line), Some(9));

    let fail_on = linter.config().lint.fail_on;
    let output = to_json(ReportOutput::new(&report, fail_on, 0));
    assert_eq!(output["summary"]["errors"], report.count_at_least(fail_on));
    let sarif = to_json(SarifLog::new(&report, fail_on, 0));
    assert_eq!(
        sarif["runs"][0]["results"].as_array().map(Vec::len),
        Some(3)
    );
    let gitlab = to_json(GitlabReport::new(&report, &RelPath::root()));
    assert_eq!(gitlab.as_array().map(Vec::len), Some(3));
}

fn to_json(output: impl serde::Serialize) -> Value {
    serde_json::to_value(output).expect("JSON")
}

#[test]
fn reads_a_workspace_from_json() {
    let input: WorkspaceInput = serde_json::from_value(json!({
        "config": "lint.select = [\"MG101\"]",
        "targets": [{ "path": "0001-x.md", "text": "No title\n" }],
    }))
    .expect("input");
    let (linter, workspace) = input.into_parts().expect("valid configuration");
    let report = linter.check_workspace(&workspace, &ResourceResults::disabled());
    assert_eq!(ids(&report), ["MG101"]);
}

#[test]
fn rejects_an_invalid_configuration() {
    let error = Config::from_toml_str("lint.select = [\"missing-titel\"]").expect_err("unknown");
    assert!(matches!(
        error,
        ConfigError::UnknownRule { suggestion: Some(name), .. } if name == "missing-title"
    ));
    let input = ConfigInput::Toml("links.timeout_seconds = 0".to_owned());
    assert!(input.into_config().is_err());
}

#[test]
fn applies_fixes() {
    let mut config = Config::default();
    config.lint.select = vec!["list-marker".to_owned()];
    let linter = Linter::new(config).expect("valid configuration");
    let text = "# Title\n\n- one\n- two\n";
    let report = linter.check_document(SourceDocument::new(path("0001-title.md"), text));
    let fixed = apply_fixes(
        text,
        report.diagnostics.iter().filter_map(|d| d.fix.as_ref()),
    );
    assert_eq!(fixed.text, "# Title\n\n* one\n* two\n");
}

#[test]
fn reads_the_rules() {
    let rule = rules::find("mg101").expect("rule");
    let meta: &RuleMeta = &rule.meta;
    assert_eq!((meta.id, meta.name), ("MG101", "missing-title"));
    assert_eq!(rule.scope(), Scope::Document);
    assert!(meta.formats.includes(InputFormat::Madr));
    let listed: Vec<_> = rule_entries().iter().map(|entry| entry.meta.id).collect();
    let registered: Vec<_> = rules::registry().iter().map(|rule| rule.meta.id).collect();
    assert_eq!(listed, registered);
}

#[test]
fn reads_the_content_of_an_adr() {
    let document = SourceDocument::new(path("0001-use-postgresql.md"), ADR);
    let format = formats::detect_enabled(&document, &Config::default().files.formats);
    let parsed = formats::parse(&document, format.expect("enabled"));
    let output = AdrOutput::new(&parsed);
    assert!(output.complete);
    assert_eq!(output.chosen_option, Some(0));
    let title = output.adr.title.as_ref().map(|title| title.value.as_str());
    assert_eq!(title, Some("Use PostgreSQL"));
}
