//! Helpers for rule unit tests.

use crate::config::Config;
use crate::diagnostics::Diagnostic;
use crate::engine::Linter;
use crate::resources::ResourceResults;
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// A complete, valid MADR used as a base for tests.
pub(crate) const VALID_MADR: &str = "---\nstatus: accepted\ndate: 2024-05-01\n---\n\n# Use PostgreSQL for Persistence\n\n## Context and Problem Statement\n\nOrders must survive a restart.\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n### Consequences\n\n* Good, because no training is needed\n";

/// A complete, valid YADR document used as a base for tests.
pub(crate) const VALID_YADR: &str = "---\nmetadata:\n  status: accepted\n  date: \"2024-05-01\"\ntitle: Use PostgreSQL for Persistence\ncontext-and-problem-statement: Orders must survive a restart.\ndecision-drivers:\n  - durability\nconsidered-options:\n  - &postgresql PostgreSQL\n  - &mongodb MongoDB\npros-and-cons-of-the-options:\n  postgresql:\n    pros: [&known known by the team]\n    cons: []\ndecision-outcome:\n  chosen-option:\n    link: *postgresql\n    justification: the team knows it well\n  consequences:\n    positive: [*known]\n    neutral: []\n";

/// YADR documents that cannot be read ([`crate::ParsedDocument::complete`] is
/// `false`), with `value` as a single-quoted string where there is room for one.
pub(crate) fn unreadable_yadr(value: &str) -> Vec<String> {
    let long = "x".repeat(1024);
    vec![
        format!("more-information: '{value}'\ntitle: [x\n"),
        format!("- '{value}'\n"),
        format!("'{value}'\n"),
        String::new(),
        "# only a comment\n".to_owned(),
        "title: x\n---\ntitle: [x\n".to_owned(),
        // Limits of the YAML parser: depth, and text repeated by aliases.
        format!("more-information: '{value}'\ntitle: {}\n", "[".repeat(200)),
        format!(
            "more-information: &a '{value} {long}'\nx: [{}]\n",
            "*a, ".repeat(2000)
        ),
    ]
}

/// The default configuration with YADR enabled.
pub(crate) fn yadr_config() -> Config {
    let mut config = Config::default();
    config.files.formats.push(crate::formats::InputFormat::Yadr);
    config.files.include.push("**/*.yaml".to_owned());
    config
}

/// Runs a single rule on one YADR document at `docs/adr/0001-test.yaml`,
/// with YADR enabled.
pub(crate) fn run_yadr(rule: &str, text: &str) -> Vec<Diagnostic> {
    let mut ws = Workspace::new();
    ws.add_target(SourceDocument::new(path("docs/adr/0001-test.yaml"), text));
    run_workspace(rule, &ws, yadr_config(), &ResourceResults::disabled())
}

pub(crate) fn path(p: &str) -> RelPath {
    RelPath::new(p).expect("valid test path")
}

/// Runs a single rule on one document at `docs/adr/0001-test.md`.
pub(crate) fn run(rule: &str, text: &str) -> Vec<Diagnostic> {
    run_at(rule, "docs/adr/0001-test.md", text)
}

/// Runs a single rule on one document at `file`.
pub(crate) fn run_at(rule: &str, file: &str, text: &str) -> Vec<Diagnostic> {
    let mut ws = Workspace::new();
    ws.add_target(SourceDocument::new(path(file), text));
    run_workspace(rule, &ws, Config::default(), &ResourceResults::disabled())
}

/// Runs a single rule on a prepared workspace with a configuration.
pub(crate) fn run_workspace(
    rule: &str,
    ws: &Workspace,
    mut config: Config,
    resources: &ResourceResults,
) -> Vec<Diagnostic> {
    config.lint.select = vec![rule.to_owned()];
    config.lint.ignore.clear();
    let linter = Linter::new(config).expect("valid test configuration");
    let report = linter.check_workspace(ws, resources);
    assert!(
        report.diagnostics.iter().all(|d| d.rule_id == rule),
        "unexpected rules in {:?}",
        report.diagnostics
    );
    report.diagnostics
}

/// The 1-based (line, column) of each diagnostic.
pub(crate) fn positions(diagnostics: &[Diagnostic]) -> Vec<(usize, usize)> {
    diagnostics
        .iter()
        .filter_map(|d| d.location.start.map(|p| (p.line, p.column)))
        .collect()
}
