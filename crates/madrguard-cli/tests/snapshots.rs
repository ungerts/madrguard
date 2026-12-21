//! Snapshot tests of the human-readable output.

use std::fs;

use assert_cmd::Command;

#[test]
fn human_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join(".git")).expect("git marker");
    fs::create_dir(dir.path().join("adr")).expect("adr");
    fs::write(
        dir.path().join("adr/0001-use-x.md"),
        "---\nstatus: [accepted]\n---\n\n# Use X\n\n## Considered Options\n\n- X\n* Y\n\n## Decision Outcome\n\nWe talked.\n\nChosen option: \"Z\". The value was 5.\n\n## Context\n\nSee [the options](#considered-option).\n",
    )
    .expect("write");
    let output = Command::cargo_bin("madrguard")
        .expect("binary")
        .current_dir(dir.path())
        .args(["check", "adr"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1));
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stdout));
}
