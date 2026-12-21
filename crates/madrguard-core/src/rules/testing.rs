//! Helpers for rule unit tests.

use crate::config::Config;
use crate::diagnostics::Diagnostic;
use crate::engine::Linter;
use crate::resources::ResourceResults;
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// A complete, valid MADR used as a base for tests.
pub(crate) const VALID_MADR: &str = "---\nstatus: accepted\ndate: 2024-05-01\n---\n\n# Use PostgreSQL for Persistence\n\n## Context and Problem Statement\n\nOrders must survive a restart.\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n### Consequences\n\n* Good, because no training is needed\n";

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
