//! Snapshot tests of the human-readable, SARIF and GitLab output.

use std::fs;

use assert_cmd::Command;

fn sample_project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join(".git")).expect("git marker");
    fs::create_dir(dir.path().join("adr")).expect("adr");
    fs::write(
        dir.path().join("adr/0001-use-x.md"),
        "---\nstatus: [accepted]\n---\n\n# Use X\n\n## Considered Options\n\n- X\n* Y\n\n## Decision Outcome\n\nWe talked.\n\nChosen option: \"Z\". The value was 5.\n\n## Context\n\nSee [the options](#considered-option).\n",
    )
    .expect("write");
    dir
}

#[test]
fn human_output() {
    let dir = sample_project();
    let output = Command::cargo_bin("madrguard")
        .expect("binary")
        .current_dir(dir.path())
        .args(["check", "adr"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1));
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stdout));
}

#[test]
fn gitlab_output() {
    let dir = sample_project();
    let output = Command::cargo_bin("madrguard")
        .expect("binary")
        .current_dir(dir.path())
        .args(["check", "adr", "--format", "gitlab"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1));
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stdout));
}

/// Checks that every result refers to its own rule, then masks the parts of a
/// SARIF run that change with every new rule: the rule indexes and the rules.
fn mask_rules(run: &mut serde_json::Value) {
    let rules = run["tool"]["driver"]["rules"].take();
    let rules = rules.as_array().expect("`rules` is an array");
    assert!(!rules.is_empty(), "the list of rules is empty");
    for result in run["results"].as_array_mut().expect("results") {
        let id = result["ruleId"].as_str().expect("`ruleId` is a string");
        let index = result.get("ruleIndex");
        let rule = index
            .and_then(serde_json::Value::as_u64)
            .and_then(|i| rules.get(usize::try_from(i).ok()?))
            .unwrap_or_else(|| {
                panic!(
                    "result for {id}: `ruleIndex` is {index:?}, not an index into {} rules",
                    rules.len()
                )
            });
        assert_eq!(
            rule["id"], id,
            "result for {id}: `ruleIndex` {index:?} refers to another rule"
        );
        result["ruleIndex"] = "[index]".into();
    }
    run["tool"]["driver"]["rules"] = "[rules]".into();
}

#[test]
fn sarif_output() {
    let dir = sample_project();
    let output = Command::cargo_bin("madrguard")
        .expect("binary")
        .current_dir(dir.path())
        .args(["check", "adr", "--format", "sarif"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1));
    let mut sarif: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    // Machine- and version-specific parts; rule descriptors are covered by
    // the core's unit tests.
    let run = &mut sarif["runs"][0];
    run["originalUriBaseIds"]["%SRCROOT%"]["uri"] = "[root]".into();
    let driver = &mut run["tool"]["driver"];
    driver["version"] = "[version]".into();
    driver["semanticVersion"] = "[version]".into();
    mask_rules(run);
    insta::assert_json_snapshot!(sarif);
}
