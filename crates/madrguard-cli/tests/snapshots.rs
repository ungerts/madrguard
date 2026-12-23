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
    let rules = driver["rules"].as_array().map_or(0, Vec::len);
    driver["rules"] = format!("[{rules} rules]").into();
    insta::assert_json_snapshot!(sarif);
}
