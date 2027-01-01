//! Runs the documented examples of all registered rules: the rule must accept
//! its valid example and report its invalid one.
//!
//! The examples are parts of one imaginary project, whose facts are defined
//! here. If the example of a new rule needs another fact, such as an existing
//! file, add it to the project.

use std::collections::BTreeSet;

use super::{Analysis, Linter};
use crate::config::Config;
use crate::diagnostics::{Fix, apply_fixes};
use crate::formats::InputFormat;
use crate::resources::{ResourceOutcome, ResourceResults};
use crate::rules::testing::{VALID_MADR, path, yadr_config};
use crate::rules::{REGISTRY, RuleMeta, Scope, find};
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// The current date.
const TODAY: &str = "2024-06-01";

/// The file that contains the example, without its extension.
const DOCUMENT: &str = "decisions/0001-use-postgresql";

/// Files to which examples link. Every other link target is missing.
const FILES: &[&str] = &["CONTRIBUTING.md", "decisions/images/overview.png"];

/// Available web pages. Every other one is broken.
const PAGES: &[&str] = &["https://www.postgresql.org/docs/"];

/// First line of an example that needs an entry of `metadata.fields`.
const FIELD: &str = "# with: ";

/// Rules whose examples cannot be tested, by ID, with the reason. An entry
/// that is not needed fails the test.
const EXCEPTIONS: &[(&str, &str)] = &[];

/// An example with the facts of the project.
pub(super) struct Example {
    workspace: Workspace,
    config: Config,
}

impl Example {
    fn new(rule: &RuleMeta, scope: Scope, text: &str) -> Self {
        // An example of a rule for several formats is written in the first.
        let mut formats = InputFormat::ALL.iter().copied();
        let format = formats.find(|f| rule.formats.includes(*f)).expect(rule.id);
        Self::in_format(format, scope, text)
    }

    /// `format` does not matter for workspace rules.
    pub(super) fn in_format(format: InputFormat, scope: Scope, text: &str) -> Self {
        let mut config = yadr_config();
        let mut workspace = Workspace::new();
        workspace.set_today(TODAY.parse().expect("date"));
        if scope == Scope::Workspace {
            add_tree(&mut workspace, text);
            return Self { workspace, config };
        }
        let mut document = text;
        if let Some((field, rest)) = text.strip_prefix(FIELD).and_then(|t| t.split_once('\n')) {
            let policy = format!("[metadata]\nfields = [{{ {field} }}]\n");
            config.metadata = Config::from_toml_str(&policy).expect(field).metadata;
            document = rest;
        }
        let extension = format.extensions()[0];
        let file = path(&format!("{DOCUMENT}.{extension}"));
        workspace.add_target(SourceDocument::new(file, document));
        FILES.iter().for_each(|file| workspace.add_file(path(file)));
        workspace.mark_listed(path("decisions"));
        Self { workspace, config }
    }

    /// Runs the rules that `select` names, or all rules.
    pub(super) fn analyze(&mut self, select: Option<&str>) -> Analysis {
        let mut config = self.config.clone();
        if let Some(rule) = select {
            config.lint.select = vec![rule.to_owned()];
        }
        let linter = Linter::new(config).expect("valid configuration");
        let requirements = linter.requirements(&self.workspace);
        for file in requirements.paths {
            self.workspace.add_missing(file);
        }
        let mut resources = ResourceResults::enabled();
        for url in requirements.urls {
            let outcome = if PAGES.contains(&url.as_str()) {
                ResourceOutcome::Valid
            } else {
                let reason = "HTTP 404".to_owned();
                ResourceOutcome::Invalid { reason }
            };
            resources.insert(url, outcome);
        }
        linter.analyze(&self.workspace, &resources)
    }

    /// IDs of all rules with a finding.
    fn reported(&mut self) -> BTreeSet<String> {
        let diagnostics = self.analyze(None).report.diagnostics;
        diagnostics.into_iter().map(|d| d.rule_id).collect()
    }
}

/// Adds the files of a directory tree as drawn by `tree`; directories end with
/// `/`. The listing of every directory is complete, and the Markdown files are
/// valid ADRs.
fn add_tree(workspace: &mut Workspace, tree: &str) {
    let mut parents: Vec<RelPath> = Vec::new();
    for line in tree.lines() {
        let name = line.trim_start_matches(['│', '├', '└', '─', ' ']);
        // Every level is indented by four characters.
        let level = (line.chars().count() - name.chars().count()) / 4;
        parents.truncate(level);
        assert_eq!(parents.len(), level, "not in a directory: {line}");
        let parent = parents.last().cloned().unwrap_or_else(RelPath::root);
        let entry = parent.join(name.trim_end_matches('/')).expect("path");
        if name.ends_with('/') {
            workspace.mark_listed(entry.clone());
            parents.push(entry);
        } else if entry.extension() == Some("md") {
            workspace.add_target(SourceDocument::new(entry, VALID_MADR));
        } else {
            workspace.add_file(entry);
        }
    }
}

/// Checks both examples of a rule.
fn check(rule: &RuleMeta, scope: Scope) -> Result<(), String> {
    let mut valid = Example::new(rule, scope, rule.valid_example);
    let analysis = valid.analyze(Some(rule.id));
    let report = &analysis.report;
    if !(report.diagnostics.is_empty() && report.failures.is_empty()) {
        return Err(format!("the valid example is reported: {report:#?}"));
    }
    if !(report.skipped.is_empty() && analysis.performed) {
        return Err(format!("the valid example is not judged: {report:#?}"));
    }

    let mut invalid = Example::new(rule, scope, rule.invalid_example);
    let report = invalid.analyze(Some(rule.id)).report;
    if report.diagnostics.is_empty() {
        return Err(format!("the invalid example is not reported: {report:#?}"));
    }
    if !(report.skipped.is_empty() && report.failures.is_empty()) {
        return Err(format!("the invalid example is not judged: {report:#?}"));
    }
    // Most examples are fragments, in both of which other rules miss something.
    // But only this rule may tell the invalid example from the valid one.
    let mut others = invalid.reported();
    others.remove(rule.id);
    let others: Vec<_> = others.difference(&valid.reported()).cloned().collect();
    if !others.is_empty() {
        return Err(format!("the invalid example also violates {others:?}"));
    }

    let fixes: Vec<&Fix> = report
        .diagnostics
        .iter()
        .filter_map(|d| d.fix.as_ref())
        .collect();
    if fixes.is_empty() == rule.fixable {
        return Err(format!("`fixable` is wrong: {report:#?}"));
    }
    if rule.fixable {
        let file = &report.diagnostics[0].location.path;
        let text = invalid.workspace.source(file).expect("document").text();
        let fixed = SourceDocument::new(file.clone(), apply_fixes(text, fixes).text);
        invalid.workspace.add_target(fixed);
        let report = invalid.analyze(Some(rule.id)).report;
        if !report.diagnostics.is_empty() {
            return Err(format!("the fixed example is reported: {report:#?}"));
        }
    }
    Ok(())
}

#[test]
fn rules_accept_valid_and_report_invalid_examples() {
    let mut failures = Vec::new();
    for rule in REGISTRY {
        let id = rule.meta.id;
        let exception = EXCEPTIONS.iter().find(|(rule, _)| *rule == id);
        match (check(&rule.meta, rule.scope()), exception) {
            (Err(problem), None) => failures.push(format!("{id}: {problem}")),
            (Ok(()), Some(_)) => failures.push(format!("{id}: needs no exception")),
            _ => {}
        }
    }
    for (id, reason) in EXCEPTIONS {
        if reason.is_empty() || !REGISTRY.iter().any(|rule| rule.meta.id == *id) {
            failures.push(format!("{id}: unknown rule or no reason"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn wrong_examples_are_found() {
    let reported = "valid example is reported";
    let unjudged = "valid example is not judged";
    for (id, valid, text, expected) in [
        ("MG101", true, "Text", reported),
        ("MG501", true, "adr/\n└── x.md", reported),
        // Skipped, because the content of the other document is unknown.
        ("MG302", true, "[x](../CONTRIBUTING.md#y)", unjudged),
        // Not applicable without a link.
        ("MG302", true, "# T", unjudged),
        ("MG101", false, "# T", "invalid example is not reported"),
        ("MG101", false, "## Context\n\n- a\n+ b", "[\"MG401\"]"),
    ] {
        let rule = find(id).expect("rule");
        let mut meta = rule.meta;
        if valid {
            meta.valid_example = text;
        } else {
            meta.invalid_example = text;
        }
        let problem = check(&meta, rule.scope()).expect_err(text);
        assert!(problem.contains(expected), "{id}: {problem}");
    }
}
