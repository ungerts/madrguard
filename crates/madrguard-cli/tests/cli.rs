//! End-to-end tests of the `madrguard` binary.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use assert_cmd::Command;
use clap::{CommandFactory, ValueEnum};
use madrguard_cli::cli::{CheckFormat, Cli};
use predicates::prelude::*;
use tempfile::TempDir;

const VALID: &str = "---\nstatus: accepted\ndate: 2024-05-01\n---\n\n# Use PostgreSQL for Persistence\n\n## Context and Problem Statement\n\nOrders must survive a restart.\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n";

/// A project with a `.git` marker so it becomes the root, and an ADR directory.
fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join(".git")).expect("git marker");
    for (path, content) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, content).expect("write");
    }
    dir
}

fn madrguard(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("madrguard").expect("binary");
    cmd.current_dir(dir);
    cmd
}

#[test]
fn valid_directory_passes() {
    let dir = project(&[("docs/decisions/0001-use-postgresql.md", VALID)]);
    madrguard(dir.path())
        .args(["check", "docs/decisions"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains(
            "All checks passed (1 document checked).",
        ));
}

#[test]
fn violations_exit_with_one_and_show_locations() {
    let dir = project(&[("docs/decisions/0001-x.md", "# A\n\n# B\n")]);
    madrguard(dir.path())
        .args(["check", "docs/decisions"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains(
            "docs/decisions/0001-x.md:3:1: error[MG109]",
        ))
        .stdout(predicate::str::contains("3 | # B"));
}

#[test]
fn links_with_very_deep_paths_are_checked() {
    let deep = "a/".repeat(200_000);
    let text = format!("{VALID}\n[a]({deep}x.md) [b](/{deep}y.md#z)\n");
    let dir = project(&[("adr/0001-x.md", &text)]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("error[MG301]"))
        .stdout(predicate::str::contains("error[MG303]"));
}

#[test]
fn deeply_nested_globs_are_invalid_configuration() {
    let glob = format!("{}a{}", "{".repeat(30_000), "}".repeat(30_000));
    let config = |section: &str, key: &str| format!("{section}\n{key} = ['{glob}']\n");
    let field = "[[metadata.fields]]\nname = 'x'\n[metadata.fields.required_when]";
    for (section, key, name) in [
        ("[files]", "include", "files.include"),
        ("[files]", "exclude", "files.exclude"),
        ("[organization]", "ignore", "organization.ignore"),
        (field, "paths", "metadata.fields.required_when.paths"),
    ] {
        let text = config(section, key);
        let dir = project(&[
            ("adr/0001-x.md", VALID),
            ("found/madrguard.toml", &text),
            ("found/0001-x.md", VALID),
        ]);
        let message = format!("invalid value for `{name}`: invalid glob starting with `{{{{");
        for args in [
            &["check", "adr", "--config", "found/madrguard.toml"][..],
            &["check", "found"],
            &["check", "-", "--config", "found/madrguard.toml"],
        ] {
            madrguard(dir.path())
                .args(args)
                .write_stdin(VALID)
                .assert()
                .code(2)
                .stderr(predicate::str::contains(&message))
                .stderr(predicate::function(|text: &str| text.len() < 1000));
        }
    }
}

#[test]
fn fail_on_threshold() {
    // Only warnings (list marker).
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0001-x.md", &text)]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(1);
    madrguard(dir.path())
        .args(["check", "adr", "--fail-on", "error"])
        .assert()
        .code(0);
    fs::write(
        dir.path().join("madrguard.toml"),
        "[lint]\nfail_on = \"error\"\n",
    )
    .expect("config");
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(0);
    madrguard(dir.path())
        .args(["check", "adr", "--fail-on", "warning"])
        .assert()
        .code(1);
}

#[test]
fn invalid_configuration_exits_with_two() {
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        ("madrguard.toml", "[lint]\nselect = [\"MG999\"]\n"),
    ]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unknown rule selector `MG999`"));
    fs::write(
        dir.path().join("madrguard.toml"),
        "[links]\ntimeout_seconds = \"ten\"\n",
    )
    .expect("write");
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("madrguard.toml"));
}

#[test]
fn invalid_invocations_exit_with_two() {
    let dir = project(&[("adr/0001-x.md", VALID)]);
    madrguard(dir.path())
        .args(["check", "missing-dir"])
        .assert()
        .code(2);
    madrguard(dir.path())
        .args(["check", "adr", "--select", "nope"])
        .assert()
        .code(2);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "xml"])
        .assert()
        .code(2);
    madrguard(dir.path())
        .args(["check", "adr", "--config", "none.toml"])
        .assert()
        .code(2);
    madrguard(dir.path()).args(["check"]).assert().code(2);
    madrguard(dir.path())
        .args(["explain", "MG999"])
        .assert()
        .code(2);
    madrguard(dir.path()).args(["frobnicate"]).assert().code(2);
}

#[test]
fn unsupported_input_format_is_reported_not_ignored() {
    let dir = project(&[("adr/0001-x.yaml", "title: x\n")]);
    madrguard(dir.path())
        .args(["check", "adr/0001-x.yaml"])
        .assert()
        .code(2)
        .stdout(predicate::str::contains(
            "add \"yadr\" to `files.formats` in madrguard.toml",
        ));
    // In a directory scan, YAML files are not selected as ADRs by default.
    let dir = project(&[("adr/0001-x.md", VALID), ("adr/config.yaml", "a: 1\n")]);
    madrguard(dir.path())
        .args(["check", "adr", "--ignore", "MG505"])
        .assert()
        .code(0);
}

const VALID_YADR: &str = "metadata:\n  status: accepted\ntitle: Use PostgreSQL for Persistence\ncontext-and-problem-statement: Orders must survive a restart.\ndecision-drivers: [durability]\nconsidered-options:\n  - &postgresql PostgreSQL\n  - &mongodb MongoDB\ndecision-outcome:\n  chosen-option:\n    link: *postgresql\n    justification: the team knows it well\n  consequences:\n    neutral: []\n";

const YADR_CONFIG: &str =
    "[files]\nformats = [\"madr\", \"yadr\"]\ninclude = [\"**/*.md\", \"**/*.yaml\"]\n";

#[test]
fn yadr_directory_is_checked_when_enabled() {
    let dir = project(&[
        ("madrguard.toml", YADR_CONFIG),
        ("adr/0001-use-postgresql.yaml", VALID_YADR),
        ("adr/0002-use-rest.md", VALID),
    ]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains(
            "All checks passed (2 documents checked).",
        ));
}

#[test]
fn yadr_violations_have_locations() {
    let text = VALID_YADR
        .replace("link: *postgresql", "link: *mongodb\n    lnk: x")
        .replace("decision-drivers: [durability]\n", "");
    let dir = project(&[
        ("madrguard.toml", YADR_CONFIG),
        ("adr/0001-x.yaml", &text),
        ("adr/0002-broken.yaml", "title: [unclosed\n"),
    ]);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "errorformat"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("adr/0001-x.yaml:11:5:"))
        .stdout(predicate::str::contains("[MG115]"))
        .stdout(predicate::str::contains("[MG117]"))
        .stdout(predicate::str::contains("adr/0002-broken.yaml:2:1:"))
        .stdout(predicate::str::contains("[MG114]"))
        // A syntax error does not cascade into missing elements.
        .stdout(predicate::str::contains("[MG101]").not());
}

#[test]
fn upstream_yadr_templates_and_examples() {
    // Copies of adr/yadr files; see tests/fixtures/yadr/README.md.
    let files = [
        (
            "yadr-template-full.yaml",
            include_str!("fixtures/yadr/yadr-template-full.yaml"),
        ),
        (
            "yadr-template-bare.yaml",
            include_str!("fixtures/yadr/yadr-template-bare.yaml"),
        ),
        (
            "use-yaml-as-adr-syntax.yaml",
            include_str!("fixtures/yadr/use-yaml-as-adr-syntax.yaml"),
        ),
        (
            "yaml-as-additional-syntax-for-madr.yaml",
            include_str!("fixtures/yadr/yaml-as-additional-syntax-for-madr.yaml"),
        ),
    ];
    let mut entries: Vec<(String, &str)> = files
        .iter()
        .map(|(name, text)| (format!("adr/{name}"), *text))
        .collect();
    entries.push(("madrguard.toml".to_owned(), YADR_CONFIG));
    let entries: Vec<(&str, &str)> = entries.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let dir = project(&entries);
    let output = madrguard(dir.path())
        .args(["check", "adr", "--ignore", "MG5", "--format", "errorformat"])
        .output()
        .expect("run");
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    // Only the documented divergences from the YADR schema remain: the bare
    // template's `good`/`bad`, and `confirmation` at the top level.
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec![
            "adr/yadr-template-bare.yaml:49:5: warning: [MG115] unknown key `good` in `decision-outcome.consequences`",
            "adr/yadr-template-bare.yaml:55:5: warning: [MG115] unknown key `bad` in `decision-outcome.consequences`",
            "adr/yadr-template-bare.yaml:59:1: warning: [MG115] unknown key `confirmation` at the top level",
            "adr/yaml-as-additional-syntax-for-madr.yaml:35:1: warning: [MG115] unknown key `confirmation` at the top level",
        ]
    );
}

#[test]
fn unreadable_yadr_document_has_one_finding() {
    let dir = project(&[
        ("madrguard.toml", YADR_CONFIG),
        ("adr/0001-a.yaml", "title: [x\n"),
    ]);
    let assert = madrguard(dir.path())
        .args(["check", "adr/0001-a.yaml", "--format", "json"])
        .assert()
        .code(1);
    let report: serde_json::Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("json");
    let found = report["diagnostics"].as_array().expect("array");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["rule_id"], "MG114");
    let skipped: Vec<_> = report["skipped"]
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|s| s["rule_id"].as_str())
        .collect();
    let with_prefix = |prefix: &str| -> Vec<_> {
        let ids = skipped.iter().filter(|id| id.starts_with(prefix));
        ids.copied().collect()
    };
    assert_eq!(with_prefix("MG11"), ["MG115", "MG116", "MG117"]);
    let links = ["MG301", "MG302", "MG303", "MG304", "MG305"];
    assert_eq!(with_prefix("MG3"), links);
    assert_eq!(with_prefix("MG6"), ["MG601", "MG602"]);
}

#[test]
fn yadr_links_are_checked() {
    let text = format!(
        "{VALID_YADR}more-information: |\n  See [ADR 2](0002-use-rest.md) and [ADR 3](0003-missing.yaml).\n"
    );
    let dir = project(&[
        ("madrguard.toml", YADR_CONFIG),
        ("adr/0001-use-postgresql.yaml", &text),
        ("adr/0002-use-rest.md", VALID),
    ]);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "errorformat"])
        .assert()
        .code(1)
        .stdout(
            "adr/0001-use-postgresql.yaml:16:37: error: [MG301] link target `0003-missing.yaml` does not exist (resolved as `adr/0003-missing.yaml`)\n",
        );
}

#[test]
fn yadr_config_without_yaml_include_is_rejected() {
    let dir = project(&[
        (
            "madrguard.toml",
            "[files]\nformats = [\"madr\", \"yadr\"]\n",
        ),
        ("adr/0001-x.md", VALID),
    ]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no pattern matches YAML files"));
}

#[test]
fn json_output_is_structured_and_deterministic() {
    let dir = project(&[
        ("adr/0001-x.md", "# A\n\n# B\n"),
        ("adr/0002-y.md", "- x\n"),
    ]);
    let run = || {
        madrguard(dir.path())
            .args(["check", "adr", "--format", "json"])
            .assert()
            .code(1)
            .get_output()
            .stdout
            .clone()
    };
    let first = run();
    assert_eq!(first, run());
    let text = String::from_utf8(first).expect("utf8");
    assert!(!text.contains('\u{1b}'), "no escape sequences");
    let json: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["tool"]["name"], "madrguard");
    let diagnostics = json["diagnostics"].as_array().expect("array");
    assert!(
        diagnostics
            .iter()
            .any(|d| d["rule_id"] == "MG109" && d["location"]["path"] == "adr/0001-x.md")
    );
    assert_eq!(
        json["summary"]["errors"].as_u64().unwrap_or_default() as usize
            + json["summary"]["warnings"].as_u64().unwrap_or_default() as usize,
        diagnostics.len()
    );
}

/// Validates a SARIF log against the official SARIF 2.1.0 JSON schema,
/// vendored from the OASIS site so the test runs offline.
fn assert_valid_sarif(sarif: &serde_json::Value) {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("schemas/sarif-schema-2.1.0.json")).expect("schema");
    let validator = jsonschema::validator_for(&schema).expect("valid schema");
    let errors: Vec<String> = validator
        .iter_errors(sarif)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(errors.is_empty(), "invalid SARIF:\n{}", errors.join("\n"));
}

#[test]
fn sarif_output_is_valid_and_deterministic() {
    let dir = project(&[
        ("adr/0001-x.md", "# A\n\n# B\n"),
        ("adr/0002-y.md", "- x\n"),
    ]);
    let run = || {
        madrguard(dir.path())
            .args(["check", "adr", "--format", "sarif"])
            .assert()
            .code(1)
            .get_output()
            .stdout
            .clone()
    };
    let first = run();
    assert_eq!(first, run());
    let sarif: serde_json::Value = serde_json::from_slice(&first).expect("valid json");
    assert_valid_sarif(&sarif);
    assert_eq!(sarif["version"], "2.1.0");
    let run = &sarif["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "madrguard");
    let root = run["originalUriBaseIds"]["%SRCROOT%"]["uri"]
        .as_str()
        .expect("root uri");
    assert!(root.starts_with("file://") && root.ends_with('/'), "{root}");
    assert_eq!(run["invocations"][0]["executionSuccessful"], true);
    let results = run["results"].as_array().expect("results");
    let multiple_titles = results
        .iter()
        .find(|r| r["ruleId"] == "MG109")
        .expect("MG109 result");
    assert_eq!(multiple_titles["level"], "error");
    let location = &multiple_titles["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "adr/0001-x.md");
    assert_eq!(location["artifactLocation"]["uriBaseId"], "%SRCROOT%");
    assert_eq!(location["region"]["startLine"], 3);
    let index = multiple_titles["ruleIndex"].as_u64().expect("index") as usize;
    assert_eq!(run["tool"]["driver"]["rules"][index]["id"], "MG109");
    assert_eq!(
        run["properties"]["summary"]["errors"]
            .as_u64()
            .unwrap_or_default() as usize
            + run["properties"]["summary"]["warnings"]
                .as_u64()
                .unwrap_or_default() as usize,
        results.len()
    );

    // The exit code does not depend on the format.
    madrguard(dir.path())
        .args([
            "check",
            "adr",
            "--format",
            "sarif",
            "--fail-on",
            "error",
            "--select",
            "MG4",
        ])
        .assert()
        .code(0);
}

#[test]
fn sarif_reports_failures_as_unsuccessful_execution() {
    let dir = project(&[]);
    fs::create_dir_all(dir.path().join("adr")).expect("mkdir");
    fs::write(dir.path().join("adr/0001-x.md"), [0xff, 0xfe, 0x00]).expect("write");
    let output = madrguard(dir.path())
        .args(["check", "adr", "--format", "sarif"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let sarif: serde_json::Value = serde_json::from_slice(&output).expect("valid json");
    assert_valid_sarif(&sarif);
    let invocation = &sarif["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    let notification = &invocation["toolExecutionNotifications"][0];
    assert_eq!(notification["level"], "error");
    assert!(
        notification["message"]["text"]
            .as_str()
            .is_some_and(|m| m.contains("not valid UTF-8"))
    );
}

#[test]
fn sarif_lists_skipped_checks_as_notifications() {
    // Loopback addresses are refused without a request: a skipped check.
    let text = format!("{VALID}\nSee [local](http://127.0.0.1:9/adr).\n");
    let dir = project(&[("adr/0001-x.md", &text), ("adr/0001-y.md", VALID)]);
    let output = madrguard(dir.path())
        .args(["check", "adr", "--check-links", "--format", "sarif"])
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let sarif: serde_json::Value = serde_json::from_slice(&output).expect("valid json");
    assert_valid_sarif(&sarif);
    let run = &sarif["runs"][0];
    let notification = &run["invocations"][0]["toolExecutionNotifications"][0];
    assert_eq!(notification["level"], "note");
    assert_eq!(notification["associatedRule"]["id"], "MG305");
    let results = run["results"].as_array().expect("results");
    assert!(results.iter().all(|r| r["ruleId"] != "MG305"));
    assert!(results.iter().any(|r| r.get("relatedLocations").is_some()));
}

#[test]
fn sarif_schema_check_rejects_invalid_logs() {
    let result = std::panic::catch_unwind(|| {
        assert_valid_sarif(&serde_json::json!({ "version": "2.1.0", "runs": [{}] }));
    });
    assert!(result.is_err(), "a run without `tool` must be rejected");
}

/// Parses a GitLab Code Quality report and checks what GitLab requires.
fn gitlab_issues(bytes: &[u8]) -> Vec<serde_json::Value> {
    assert_eq!(bytes.first(), Some(&b'['), "an array without a BOM");
    let issues: Vec<serde_json::Value> = serde_json::from_slice(bytes).expect("json array");
    let mut fingerprints = std::collections::BTreeSet::new();
    for issue in &issues {
        for key in ["description", "check_name", "fingerprint"] {
            assert!(issue[key].as_str().is_some_and(|s| !s.is_empty()), "{key}");
        }
        let severity = issue["severity"].as_str().expect("severity");
        assert!(["info", "minor", "major", "critical", "blocker"].contains(&severity));
        let path = issue["location"]["path"].as_str().expect("path");
        assert!(
            !path.starts_with(['.', '/']) && !path.contains('\\'),
            "{path}"
        );
        assert!(issue["location"]["lines"]["begin"].as_u64() >= Some(1));
        assert!(fingerprints.insert(issue["fingerprint"].to_string()));
    }
    issues
}

#[test]
fn gitlab_output_is_valid_and_keeps_exit_codes() {
    let dir = project(&[
        ("adr/0001-x.md", "# A\n\n# B\n\n# C\n"),
        ("ok/0001-use-postgresql.md", VALID),
    ]);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "gitlab", "-o", "report.json"])
        .assert()
        .code(1)
        .stdout("");
    let issues = gitlab_issues(&fs::read(dir.path().join("report.json")).expect("report"));
    let titles = issues
        .iter()
        .find(|i| i["check_name"] == "MG109 multiple-titles")
        .expect("MG109 issue");
    assert_eq!(titles["severity"], "major");
    assert_eq!(titles["location"]["path"], "adr/0001-x.md");
    assert_eq!(titles["location"]["lines"]["begin"], 3);

    madrguard(dir.path())
        .args(["check", "ok", "--format", "gitlab"])
        .assert()
        .code(0)
        .stdout("[]\n");
}

#[test]
fn gitlab_paths_are_relative_to_the_repository() {
    let dir = project(&[
        ("services/shop/madrguard.toml", ""),
        ("services/shop/adr/0001-x.md", "# A\n\n# B\n"),
    ]);
    // Neither the project root nor the current directory matters.
    for (cwd, target) in [("", "services/shop/adr"), ("services/shop", "adr")] {
        let output = madrguard(&dir.path().join(cwd))
            .args(["check", target, "--format", "gitlab"])
            .assert()
            .code(1)
            .get_output()
            .stdout
            .clone();
        let issues = gitlab_issues(&output);
        assert!(!issues.is_empty());
        for issue in issues {
            assert_eq!(issue["location"]["path"], "services/shop/adr/0001-x.md");
        }
    }
}

#[test]
fn gitlab_failures_go_to_stderr() {
    let dir = project(&[]);
    fs::create_dir_all(dir.path().join("adr")).expect("mkdir");
    fs::write(dir.path().join("adr/0001-x.md"), [0xff, 0xfe, 0x00]).expect("write");
    madrguard(dir.path())
        .args(["check", "adr", "--format", "gitlab", "--quiet"])
        .assert()
        .code(2)
        .stdout("[]\n")
        .stderr(predicate::str::contains("error: adr/0001-x.md: "))
        .stderr(predicate::str::contains("not valid UTF-8"));
}

#[test]
fn github_actions_and_errorformat_output() {
    let dir = project(&[("adr/0001-x.md", "# A\n\n# B\n")]);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "github-actions", "--select", "MG109"])
        .assert()
        .code(1)
        .stdout("::error file=adr/0001-x.md,line=3,col=1,endLine=3,endColumn=4,title=MG109 multiple-titles::`B` is a second level 1 heading%0Ahelp: use level 2 or lower for everything but the title\n");
    madrguard(dir.path())
        .args([
            "check",
            "adr",
            "--format",
            "errorformat",
            "--select",
            "MG109",
        ])
        .assert()
        .code(1)
        .stdout("adr/0001-x.md:3:1: error: [MG109] `B` is a second level 1 heading\n");
}

/// The paths of the annotations when `check` runs with `args` in `cwd`.
fn annotated_paths(cwd: &Path, args: &[&str]) -> Vec<String> {
    let output = madrguard(cwd)
        .args(["check", "--format", "github-actions"])
        .args(["--select", "MG109"])
        .args(args)
        .write_stdin("# A\n\n# B\n")
        .output()
        .expect("run");
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    let path = |line: &str| {
        let (_, rest) = line.split_once(" file=").expect("path");
        let end = rest.find(",line=").or_else(|| rest.find("::"));
        rest[..end.expect("end of the path")].to_owned()
    };
    stdout.lines().map(path).collect()
}

#[test]
fn github_paths_are_relative_to_the_repository() {
    let dir = project(&[
        ("docs/adr/0001-x.md", "# A\n\n# B\n"),
        ("services/shop/madrguard.toml", ""),
        ("services/shop/adr/0001-x.md", "# A\n\n# B\n"),
    ]);
    // Reported as a failure instead of a finding.
    for adr in ["docs/adr", "services/shop/adr"] {
        fs::write(dir.path().join(adr).join("0002-y.md"), b"# \xff").expect("write");
    }
    let named = ["-", "--stdin-filename"];
    for (adr, runs) in [
        (
            "docs/adr",
            [
                ("", "docs/adr"),
                ("docs", "adr"),
                ("services/shop", "../../docs/adr"),
            ],
        ),
        (
            "services/shop/adr",
            [
                ("", "services/shop/adr"),
                ("services/shop", "adr"),
                ("docs", "../services/shop/adr"),
            ],
        ),
    ] {
        let finding = format!("{adr}/0001-x.md");
        for (cwd, target) in runs {
            let cwd = dir.path().join(cwd);
            assert_eq!(
                annotated_paths(&cwd, &[target]),
                [finding.clone(), format!("{adr}/0002-y.md")],
                "{target} in {}",
                cwd.display()
            );
            let name = format!("{target}/0001-x.md");
            let args = [named[0], named[1], &name];
            assert_eq!(annotated_paths(&cwd, &args), [finding.as_str()]);
        }
    }
    // `.git` is a file in linked worktrees and submodules.
    let linked = dir.path().join("services/shop");
    fs::write(linked.join(".git"), "gitdir: elsewhere\n").expect("write");
    let expected = ["adr/0001-x.md", "adr/0002-y.md"];
    assert_eq!(annotated_paths(&linked.join("adr"), &["."]), expected);
}

#[test]
fn github_paths_of_stdin_without_a_name_are_labels() {
    let dir = project(&[("docs/x.txt", ""), ("services/shop/madrguard.toml", "")]);
    for cwd in ["", "docs", "services/shop"] {
        let paths = annotated_paths(&dir.path().join(cwd), &["-"]);
        assert_eq!(paths, ["stdin.md"], "{cwd}");
    }
    // Unchanged in the root of the repository.
    let paths = annotated_paths(dir.path(), &["-", "--root", "services/shop"]);
    assert_eq!(paths, ["services/shop/stdin.md"]);
}

#[test]
fn github_paths_without_a_repository_are_relative_to_the_current_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shop = dir.path().join("shop");
    fs::create_dir_all(shop.join("adr")).expect("mkdir");
    fs::write(shop.join("madrguard.toml"), "").expect("write");
    fs::write(shop.join("adr/0001-x.md"), "# A\n\n# B\n").expect("write");
    for (cwd, target, expected) in [
        ("", "shop/adr", "shop/adr/0001-x.md"),
        ("shop", "adr", "adr/0001-x.md"),
        ("shop/adr", ".", "0001-x.md"),
    ] {
        let paths = annotated_paths(&dir.path().join(cwd), &[target]);
        assert_eq!(paths, [expected], "{cwd}");
    }
}

#[test]
fn stdin_with_logical_filename_resolves_links() {
    let dir = project(&[("adr/0002-other.md", "# Other\n\n## Details\n")]);
    let text = VALID.replace(
        "the team knows it well.",
        "the team knows it well, see [other](0002-other.md#details) and [bad](0002-other.md#nope).",
    );
    madrguard(dir.path())
        .args([
            "check",
            "-",
            "--stdin-filename",
            "adr/0001-x.md",
            "--format",
            "errorformat",
        ])
        .write_stdin(text)
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains("adr/0001-x.md").and(predicate::str::contains(
                "[MG302] anchor `#nope` does not exist in `adr/0002-other.md`",
            )),
        )
        .stdout(predicate::str::contains("#details").not());
    madrguard(dir.path())
        .args(["check", "-", "adr"])
        .assert()
        .code(2);
    madrguard(dir.path())
        .args(["check", "-", "--fix"])
        .write_stdin("x")
        .assert()
        .code(2);
}

/// Runs `check -` on `text` and returns exit code, stdout and stderr.
fn check_unnamed(cwd: &Path, args: &[&str], text: &str) -> (i32, String, String) {
    let assert = madrguard(cwd)
        .args(["check", "-", "--today", "2026-01-01"])
        .args(args)
        .write_stdin(text)
        .assert();
    let output = assert.get_output();
    (
        output.status.code().expect("exit code"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn stdin_without_a_name_skips_checks_of_the_name() {
    // Neither the neighbors nor a file named like the label play a role.
    let dir = project(&[("stdin.md", "decoy"), ("0003-x.md", VALID)]);
    let (code, stdout, stderr) = check_unnamed(dir.path(), &["-v"], VALID);
    let skips: String = ["MG501", "MG502", "MG503", "MG504", "MG505"]
        .map(|id| format!("stdin.md: skipped {id}: the path of the document is unknown\n"))
        .concat();
    assert_eq!(
        stdout,
        format!("{skips}\nNo problems found (1 document checked).\n")
    );
    // Only the context that `-v` shows.
    assert_eq!((code, stderr.lines().count()), (0, 4), "{stderr}");
    assert!(stderr.starts_with("Project root: `"), "{stderr}");
    assert!(
        stderr.ends_with("\nExternal links: not checked\n"),
        "{stderr}"
    );

    // A name that violates the rule is still reported, also this one.
    for name in ["stdin.md", "docs/draft.md"] {
        let args = ["--stdin-filename", name, "--format", "errorformat"];
        let (code, stdout, _) = check_unnamed(dir.path(), &args, VALID);
        let file = name.rsplit('/').next().unwrap_or(name);
        assert_eq!(
            stdout,
            format!("{name}:1:1: error: [MG501] file name `{file}` does not start with a number\n")
        );
        assert_eq!(code, 1);
    }

    // The assumed format is MADR, whatever the text looks like.
    let config = format!("{YADR_CONFIG}\n[lint]\nselect = [\"MG101\"]\n");
    let dir = project(&[("madrguard.toml", &config)]);
    let (code, stdout, _) = check_unnamed(dir.path(), &["--format", "errorformat"], VALID_YADR);
    assert!(stdout.contains("[MG101]"), "{stdout}");
    assert_eq!(code, 1);
}

#[test]
fn stdin_without_a_name_keeps_content_findings() {
    let text = VALID
        .replace("* PostgreSQL", "- PostgreSQL")
        .replace("status: accepted", "status: accepted ")
        + "\n# Extra\n\n[a](#none) [b](/gone.md) [c](~/x) [d](/docs/other.md#none)\n";
    let dir = project(&[("docs/other.md", "# Other\n")]);
    for format in ["json", "sarif", "gitlab", "github-actions", "errorformat"] {
        let args = ["--ignore", "MG5", "--format", format];
        let unnamed = check_unnamed(dir.path(), &args, &text);
        let named = [&args[..], &["--stdin-filename", "stdin.md"]].concat();
        assert_eq!(unnamed, check_unnamed(dir.path(), &named, &text));
        for id in ["MG109", "MG203", "MG302", "MG303", "MG304", "MG401"] {
            assert!(unnamed.1.contains(id), "{id} in {}", unnamed.1);
        }
        assert_eq!(unnamed.0, 1);
    }
}

#[test]
fn stdin_without_a_name_does_not_resolve_relative_links() {
    // The relative targets exist neither here nor as seen from `stdin.md`,
    // except for one, which has no such heading.
    let text =
        format!("{VALID}\n[a](gone.md) [b](../../b.png) [c](other.md#none) [d](/other.md)\n");
    let dir = project(&[("other.md", "# Other\n")]);
    let args = ["--select", "MG3", "--format", "json"];
    let (code, stdout, _) = check_unnamed(dir.path(), &args, &text);
    let report: serde_json::Value = serde_json::from_str(&stdout).expect("json");
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(report["skipped"].as_array().map(Vec::len), Some(4));
    assert_eq!(
        report["skipped"][0]["reason"],
        "the path of the document is unknown, so the relative link target `gone.md` \
         cannot be resolved"
    );
    assert_eq!(code, 0);

    // Without the link to `/other.md`, nothing can be judged.
    let text = text.replace("[d](/other.md)", "");
    let (code, _, stderr) = check_unnamed(dir.path(), &["--select", "MG301,MG302"], &text);
    assert!(stderr.contains("MG301, MG302 skipped"), "{stderr}");
    assert_eq!(code, 2);
}

/// Checks standard input under `name` and returns exit code, stdout and stderr.
fn check_stdin(cwd: &Path, root: &str, name: &str, text: &str) -> (i32, String, String) {
    let assert = madrguard(cwd)
        .args(["check", "-", "--format", "json", "--root", root])
        .args(["--stdin-filename", name])
        .write_stdin(text)
        .assert();
    let output = assert.get_output();
    (
        output.status.code().expect("exit code"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A directory with the project `p`, whose ADRs have findings that depend on
/// the configuration next to them and on neighboring files, and with a decoy
/// that has the same relative names.
fn project_below_working_directory() -> TempDir {
    let madr = VALID.replace(
        "the team knows it well.",
        "see [other](0003-other.md#details), [bad](0003-other.md#nope) and [gone](gone.md).",
    );
    let yadr = VALID_YADR.replace("link: *postgresql", "link: *mongodb\n    lnk: x");
    let config = format!("{YADR_CONFIG}\n[lint]\nignore = [\"MG303\"]\n");
    project(&[
        ("p/docs/madrguard.toml", &config),
        ("p/docs/adr/0001-x.md", &format!("{madr}\n# Extra\n")),
        ("p/docs/adr/0002-y.yaml", &yadr),
        ("p/docs/adr/0003-other.md", "# Other\n\n## Details\n"),
        ("docs/madrguard.toml", "invalid"),
        ("docs/adr/0001-x.md", "decoy"),
    ])
}

#[test]
fn stdin_names_are_relative_to_an_explicit_root() {
    let dir = project_below_working_directory();
    // On macOS, the temporary directory is reached through a symbolic link, but
    // the current directory of a process is not. Absolute paths have to be
    // spelled like the paths that madrguard derives from it.
    let base = if cfg!(windows) {
        dir.path().to_path_buf()
    } else {
        dir.path().canonicalize().expect("resolve")
    };
    let root = base.join("p");
    let elsewhere = tempfile::tempdir().expect("tempdir");
    let absolute_root = root.to_str().expect("UTF-8");
    let with_separator = format!("{absolute_root}/");
    for (file, rule) in [
        ("docs/adr/0001-x.md", "MG302"),
        ("docs/adr/0002-y.yaml", "MG115"),
    ] {
        let text = fs::read_to_string(root.join(file)).expect("read");
        let by_path = madrguard(&base)
            .args(["check", "--format", "json", "--root", "p"])
            .arg(root.join(file))
            .assert()
            .code(1)
            .stdout(predicate::str::contains(rule))
            .stdout(predicate::str::contains("MG303").not());
        let expected = String::from_utf8_lossy(&by_path.get_output().stdout).into_owned();

        let detour = format!("./docs/x/../../../p/{file}");
        let absolute = root.join(file);
        let names = [file, &detour, absolute.to_str().expect("UTF-8")];
        for (cwd, root) in [
            (base.as_path(), "p"),
            (&base, "./docs/../p/"),
            (&base, absolute_root),
            (&root, "."),
            (&root.join("docs/adr"), "../.."),
            (elsewhere.path(), &with_separator),
        ] {
            for name in names {
                assert_eq!(
                    check_stdin(cwd, root, name, &text),
                    (1, expected.clone(), String::new()),
                    "{name} below {root} from {}",
                    cwd.display()
                );
            }
        }
    }
}

#[test]
fn stdin_names_below_an_explicit_root_need_no_file() {
    let dir = project_below_working_directory();
    // Neither the directory nor the file exists.
    let (code, stdout, _) = check_stdin(dir.path(), "p", "docs/new/0004-z.md", "# A\n\n# B\n");
    assert_eq!(code, 1);
    assert!(stdout.contains("\"path\": \"docs/new/0004-z.md\""));
    assert!(stdout.contains("MG109"), "{stdout}");
    // The text on standard input counts, not the file.
    let (code, stdout, _) = check_stdin(dir.path(), "p", "docs/adr/0001-x.md", VALID);
    assert_eq!(code, 0, "{stdout}");
    // YADR is not enabled outside `docs`.
    let (code, stdout, _) = check_stdin(dir.path(), "p", "0002-y.yaml", VALID_YADR);
    assert_eq!(code, 2);
    assert!(stdout.contains("add \\\"yadr\\\" to `files.formats`"));
}

#[test]
fn stdin_names_outside_an_explicit_root_are_rejected() {
    let dir = project_below_working_directory();
    let at = |path: &str| {
        let segments = path.split('/');
        segments.fold(dir.path().to_path_buf(), |path, s| path.join(s))
    };
    let decoy = at("docs/adr/0001-x.md");
    let mut cases = vec![
        ("../x.md", at("x.md")),
        ("docs/../../p2/x.md", at("p2/x.md")),
        (decoy.to_str().expect("UTF-8"), at("docs/adr/0001-x.md")),
    ];
    if cfg!(windows) {
        // Relative to the current directory of a drive.
        cases.push(("C:x.md", "C:x.md".into()));
    }
    for (name, resolved) in cases {
        // The decoy has an invalid configuration, which would be found first.
        let config = at("p/docs/madrguard.toml");
        for cwd in [dir.path(), &at("p/docs")] {
            madrguard(cwd)
                .args(["check", "-", "--stdin-filename", name, "--root"])
                .arg(at("p"))
                .arg("--config")
                .arg(&config)
                .write_stdin(VALID)
                .assert()
                .code(2)
                .stdout("")
                .stderr(format!(
                    "error: `{}` is outside the project root `{}`; \
                     use --root to choose another root\n\n\
                     For more information, try 'madrguard check --help'.\n",
                    resolved.display(),
                    at("p").display()
                ));
        }
    }
}

#[test]
fn stdin_names_without_a_root_are_relative_to_the_working_directory() {
    let dir = project_below_working_directory();
    let run = |cwd: &str, args: &[&str]| {
        madrguard(&dir.path().join(cwd))
            .args(["check", "-", "--format", "json"])
            .args(args)
            .write_stdin("# A\n\n# B\n")
            .assert()
    };
    let config = ["--config", "docs/madrguard.toml"];
    for (cwd, args) in [
        ("p", &["--stdin-filename", "docs/adr/0001-x.md"][..]),
        ("p/docs/adr", &["--stdin-filename", "0001-x.md"]),
        // The root is the directory of the configuration file, but the name
        // does not refer to it.
        (
            "p",
            &[&config[..], &["--stdin-filename", "docs/adr/0001-x.md"]].concat(),
        ),
    ] {
        run(cwd, args)
            .code(1)
            .stdout(predicate::str::contains("\"path\": \"adr/0001-x.md\""));
    }
    run(
        "p",
        &[&config[..], &["--stdin-filename", "adr/0001-x.md"]].concat(),
    )
    .code(2)
    .stderr(
        "error: --stdin-filename lies outside the project root\n\n\
         For more information, try 'madrguard check --help'.\n",
    );
}

#[test]
fn stdin_names_work_below_a_linked_root() {
    let dir = project_below_working_directory();
    let (original, link) = (dir.path().join("p"), dir.path().join("link"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&original, &link).expect("symbolic link");
    // Junctions, unlike symbolic links, need no privilege.
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &original])
            .output()
            .expect("cmd")
            .status
            .success()
    );
    let name = "docs/adr/0001-x.md";
    let text = fs::read_to_string(original.join(name)).expect("read");
    let expected = check_stdin(dir.path(), "p", name, &text);
    assert_eq!(expected.0, 1);
    assert_eq!(check_stdin(dir.path(), "link", name, &text), expected);
    assert_eq!(check_stdin(&link, ".", name, &text), expected);
}

#[test]
fn output_protection_covers_stdin_names_below_an_explicit_root() {
    let dir = project_below_working_directory();
    let name = "docs/adr/0001-x.md";
    let run = |target: &str| {
        madrguard(dir.path())
            .args(["check", "-", "--root", "p", "--stdin-filename", name])
            .args(["--force", "--output", target])
            .write_stdin(VALID)
            .assert()
    };
    let protected = dir.path().join("p").join(name);
    let before = fs::read(&protected).expect("read");
    run("p/docs/adr/0001-x.md")
        .code(2)
        .stderr(predicate::str::contains("one of the checked documents"));
    assert_eq!(fs::read(&protected).expect("read"), before);
    // The file with this name in the working directory is not the input.
    run(name).code(0).stderr("");
    assert_ne!(fs::read(dir.path().join(name)).expect("read"), b"decoy");
}

#[test]
fn output_file_requires_force_to_overwrite() {
    let dir = project(&[("adr/0001-x.md", VALID), ("report.json", "old")]);
    madrguard(dir.path())
        .args([
            "check",
            "adr",
            "--format",
            "json",
            "--output",
            "report.json",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--force"));
    madrguard(dir.path())
        .args([
            "check",
            "adr",
            "--format",
            "json",
            "--output",
            "report.json",
            "--force",
        ])
        .assert()
        .code(0)
        .stdout("");
    let report = fs::read_to_string(dir.path().join("report.json")).expect("report");
    assert!(report.contains("\"schema_version\": 1"));
}

/// Runs `check adr` with the given report target, with and without `--force`,
/// and expects a rejection that leaves `protected` untouched. Fixes and link
/// checks are requested, so the test also covers the order of side effects.
fn assert_output_rejected(dir: &Path, target: &str, protected: &str) {
    let adr = dir.join("adr/0001-x.md");
    let adr_before = fs::read(&adr).expect("read");
    let before = fs::read(dir.join(protected)).expect("read");
    for force in [&[][..], &["--force"]] {
        madrguard(dir)
            .args(["check", "adr", "-f", "json", "--fix", "--check-links"])
            .args(["-o", target])
            .args(force)
            .assert()
            .code(2)
            .stdout("")
            .stderr(
                predicate::str::contains("--force does not lift this protection")
                    .and(predicate::str::contains("Checking").not()),
            );
        assert_eq!(fs::read(dir.join(protected)).expect("read"), before);
        assert_eq!(fs::read(&adr).expect("read"), adr_before, "fixes applied");
    }
}

/// A project whose ADR has a fixable finding and an external link.
fn project_with_side_effects() -> TempDir {
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL")
        + "\nSee [local](http://127.0.0.1:9/adr) and [other](../notes/other.md#other).\n";
    project(&[
        ("adr/0001-x.md", &text),
        ("notes/other.md", "# Other\n"),
        ("madrguard.toml", "[lint]\nignore = [\"MG502\"]\n"),
    ])
}

#[test]
fn output_never_replaces_inputs_or_the_configuration() {
    let dir = project_with_side_effects();
    let absolute = dir.path().join("adr/0001-x.md");
    for target in [
        "adr/0001-x.md",
        "./adr/../adr/0001-x.md",
        absolute.to_str().expect("UTF-8"),
    ] {
        assert_output_rejected(dir.path(), target, "adr/0001-x.md");
    }
    assert_output_rejected(dir.path(), "madrguard.toml", "madrguard.toml");
    assert_output_rejected(dir.path(), "adr/../madrguard.toml", "madrguard.toml");
    // Only read to check the link to its heading.
    assert_output_rejected(dir.path(), "notes/other.md", "notes/other.md");
}

#[test]
fn output_never_replaces_an_explicitly_given_configuration() {
    let dir = project(&[("adr/0001-x.md", VALID), ("shared/lint.toml", "")]);
    madrguard(dir.path())
        .args(["check", "adr", "--config", "shared/lint.toml"])
        .args(["--root", ".", "-o", "shared/lint.toml", "--force"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("active configuration"));
    let config = fs::read_to_string(dir.path().join("shared/lint.toml")).expect("read");
    assert_eq!(config, "");
}

/// Case-insensitive file systems are the default on Windows and macOS. On a
/// case-sensitive one the other spelling is a different, new file.
#[test]
fn output_protection_recognizes_other_letter_case() {
    let dir = project_with_side_effects();
    if !dir.path().join("ADR/0001-X.MD").exists() {
        if cfg!(windows) {
            panic!("expected a case-insensitive file system");
        }
        eprintln!("not tested: this file system is case-sensitive");
        return;
    }
    assert_output_rejected(dir.path(), "ADR/0001-X.MD", "adr/0001-x.md");
    assert_output_rejected(dir.path(), "MadrGuard.TOML", "madrguard.toml");
}

#[test]
fn output_protection_recognizes_hard_links() {
    let dir = project_with_side_effects();
    for (original, link) in [
        ("adr/0001-x.md", "adr-link.json"),
        ("madrguard.toml", "config-link.json"),
    ] {
        fs::hard_link(dir.path().join(original), dir.path().join(link)).expect("hard link");
        assert_output_rejected(dir.path(), link, original);
    }
}

#[test]
fn output_protection_recognizes_symbolic_links() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let dir = project_with_side_effects();
    for (original, link) in [
        ("adr/0001-x.md", "adr-link.json"),
        ("madrguard.toml", "config-link.json"),
    ] {
        if let Err(e) = symlink(dir.path().join(original), dir.path().join(link)) {
            // Windows requires a privilege or the developer mode.
            if cfg!(unix) {
                panic!("cannot create a symbolic link: {e}");
            }
            eprintln!("not tested: this system cannot create symbolic links: {e}");
            return;
        }
        assert_output_rejected(dir.path(), link, original);
    }
    // The input is the link, the target its original.
    madrguard(dir.path())
        .args(["check", "adr-link.json", "--force", "-o", "adr/0001-x.md"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("checked documents"));
}

#[test]
fn output_protection_covers_the_document_named_for_stdin() {
    let dir = project(&[("adr/0001-x.md", VALID), ("stdin.md", "old report")]);
    let run = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "-", "--force"])
            .args(args)
            .write_stdin(VALID)
            .assert()
    };
    run(&["--stdin-filename", "adr/0001-x.md", "-o", "adr/0001-x.md"]).code(2);
    let adr = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert_eq!(adr, VALID);
    // Without a name, the label `stdin.md` does not stand for a file.
    run(&["-o", "stdin.md"]).stderr("");
    let report = fs::read_to_string(dir.path().join("stdin.md")).expect("read");
    assert_ne!(report, "old report");
    // A link can lead to the file of that name, which is then read.
    madrguard(dir.path())
        .args(["check", "-", "--force", "-o", "stdin.md"])
        .write_stdin(format!("{VALID}\n[x](/stdin.md#y)\n"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("read to check links"));
    let unchanged = fs::read_to_string(dir.path().join("stdin.md")).expect("read");
    assert_eq!(unchanged, report);
}

/// The names in the project directory except the `.git` marker, to find files
/// left behind.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .expect("directory")
        .map(|entry| entry.expect("entry").file_name().into_string())
        .collect::<Result<_, _>>()
        .expect("UTF-8");
    names.retain(|name| name != ".git");
    names.sort();
    names
}

#[test]
fn output_files_contain_what_stdout_shows() {
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL") + "\nÄ [x](missing.md)\n";
    let dir = project(&[("adr/0001-x.md", &text)]);
    let check = |args: &[&str]| {
        let assert = madrguard(dir.path())
            .args(["check", "adr", "--today", "2026-01-01"])
            .args(args)
            .assert()
            .code(1);
        assert.get_output().stdout.clone()
    };
    for format in [
        "human",
        "json",
        "github-actions",
        "errorformat",
        "sarif",
        "gitlab",
    ] {
        let expected = check(&["-f", format]);
        assert!(!expected.is_empty());
        for force in [&[][..], &["--force"]] {
            assert!(check(&[&["-f", format, "-o", format][..], force].concat()).is_empty());
            let report = fs::read(dir.path().join(format)).expect("report");
            assert_eq!(report, expected, "{format} {force:?}");
            // Longer than the new report, for the second round.
            fs::write(dir.path().join(format), [report, b"old".to_vec()].concat()).expect("write");
        }
        fs::remove_file(dir.path().join(format)).expect("remove");
    }
    assert_eq!(entries(dir.path()), ["adr"]);
}

#[test]
fn a_report_that_cannot_be_written_tells_about_fixes() {
    let dir = project(&[
        (
            "adr/0001-x.md",
            &VALID.replace("* PostgreSQL", "- PostgreSQL"),
        ),
        ("report.json", "old"),
    ]);
    let report = dir.path().join("report.json");
    let writable = fs::metadata(&report).expect("file").permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&report, read_only).expect("read-only");
    if fs::OpenOptions::new().write(true).open(&report).is_ok() {
        eprintln!("not tested: this user may write protected files");
        return;
    }
    let check = |args: &[&str]| {
        let assert = madrguard(dir.path())
            .args(["check", "adr", "-f", "json", "-o", "report.json", "--force"])
            .args(args)
            .assert()
            .code(2)
            .stdout("");
        String::from_utf8(assert.get_output().stderr.clone()).expect("UTF-8")
    };
    let without_fix = check(&[]);
    let first = check(&["--fix"]);
    let second = check(&["--fix"]);
    // Windows removes no read-only files.
    fs::set_permissions(&report, writable).expect("writable");

    let unchanged = "the existing file is unchanged";
    assert!(without_fix.ends_with(&format!("; {unchanged}\n")));
    let (error, files) = first.split_once(":\n").expect("a list of files");
    assert!(error.ends_with(&format!("; {unchanged}; 1 fix was already applied")));
    assert_eq!(statuses(files), ["fixed: 0001-x.md (1 fix)"]);
    assert!(second.ends_with(&format!("; {unchanged}; no fixes were applied\n")));
    let adr = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert!(adr.contains("* PostgreSQL"));
    assert_eq!(fs::read_to_string(&report).expect("read"), "old");
    assert_eq!(entries(dir.path()), ["adr", "report.json"]);
}

/// A limit of the file size makes the operating system refuse a part of the
/// report, like a full disk.
#[cfg(unix)]
#[test]
fn an_incomplete_report_never_appears() {
    let dir = project(&[
        ("adr/0001-x.md", &VALID.replace("status: accepted", "")),
        ("old.json", "old"),
    ]);
    let check = |args: &str| {
        // Without the trap, exceeding the limit kills the process.
        let script = format!("trap '' XFSZ; ulimit -f 1; exec \"$0\" check adr -f sarif {args}");
        Command::new("sh")
            .current_dir(dir.path())
            .args(["-c", &script])
            .arg(assert_cmd::cargo::cargo_bin!("madrguard"))
            .assert()
            .code(2)
            .stderr(predicate::str::contains("cannot write"));
    };
    check("-o new.json");
    check("-o new.json --force");
    check("-o old.json --force");
    assert_eq!(entries(dir.path()), ["adr", "old.json"]);
    let old = fs::read_to_string(dir.path().join("old.json")).expect("read");
    assert_eq!(old, "old");
}

#[test]
fn unusable_output_is_rejected_before_fixes_and_link_checks() {
    let (base, handle) = serve(2);
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL") + &format!("\nSee <{base}/ok>.\n");
    let dir = project(&[
        ("adr/0001-x.md", &text),
        ("reports/old.json", "old"),
        (
            "madrguard.toml",
            "[links]\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
    ]);
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr", "-f", "json", "--fix", "--check-links"])
            .args(args)
            .assert()
    };
    let adr = || fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");

    for (args, message) in [
        (&["-o", "reports/old.json"][..], "already exists"),
        (&["-o", "reports"], "is a directory"),
        (&["-o", "reports", "--force"], "is a directory"),
        (&["-o", "missing/new.json"], "does not exist"),
        (&["-o", "missing/new.json", "--force"], "does not exist"),
        (&["-o", "reports/old.json/new.json"], "is not a directory"),
    ] {
        check(args)
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains(message).and(predicate::str::contains("\n").count(1)));
        assert_eq!(adr(), text, "fixes applied with {args:?}");
    }
    let old = fs::read_to_string(dir.path().join("reports/old.json")).expect("read");
    assert_eq!(old, "old");
    assert!(!dir.path().join("missing").exists());

    // The server answers in order, so its first request shows that the
    // rejected runs sent none. The same run with a usable target sends one.
    let mut stream =
        std::net::TcpStream::connect(base.trim_start_matches("http://")).expect("connect");
    stream
        .write_all(b"GET /marker HTTP/1.1\r\n\r\n")
        .expect("send");
    check(&["-o", "reports/new.json"]).code(0);
    assert_ne!(adr(), text);
    assert!(dir.path().join("reports/new.json").exists());
    let requests = handle.join().expect("server");
    assert_eq!(requests, ["GET /marker HTTP/1.1", "HEAD /ok HTTP/1.1"]);
}

#[test]
fn fix_is_safe_and_idempotent() {
    let text = "---\nstatus: accepted   \n---\n\n# Use X \n\n## Context and Problem Statement\n\nWhy.\n\n## Considered Options\n\n- X\n+ Y\n\n## Decision Outcome\n\nChosen option: \"X\", because y.\n";
    let dir = project(&[("adr/0001-use-x.md", text)]);
    madrguard(dir.path())
        .args(["check", "adr", "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Fixed 4 problems."));
    let fixed = fs::read_to_string(dir.path().join("adr/0001-use-x.md")).expect("read");
    let expected = "---\nstatus: accepted\n---\n\n# Use X\n\n## Context and Problem Statement\n\nWhy.\n\n## Considered Options\n\n* X\n* Y\n\n## Decision Outcome\n\nChosen option: \"X\", because y.\n";
    assert_eq!(fixed, expected);
    // Second run changes nothing.
    madrguard(dir.path())
        .args(["check", "adr", "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Fixed").not());
    assert_eq!(
        fixed,
        fs::read_to_string(dir.path().join("adr/0001-use-x.md")).expect("read")
    );
}

/// Everything outside the fixed places stays as it is, byte for byte.
#[test]
fn a_fix_that_would_change_the_structure_is_not_applied() {
    for (text, fixed, finding, help) in [
        (
            "+ * -\n\na \n",
            "+ * -\n\na\n",
            "list item uses `+` as marker; expected `*`",
            "line 1 could become a thematic break",
        ),
        (
            "f\r\t\n-\n",
            "f\r\t\n*\n",
            "trailing whitespace",
            "become one line ending",
        ),
    ] {
        let dir = project(&[("adr/0001-x.md", text)]);
        madrguard(dir.path())
            .args(["check", "adr", "--select", "MG4", "--fix"])
            .assert()
            .code(1)
            .stdout(predicate::str::contains(finding))
            .stdout(predicate::str::contains(help))
            .stdout(predicate::str::contains("Fixed 1 problem."))
            .stdout(predicate::str::contains("fixable with --fix").not())
            .stdout(predicate::str::contains("fix available").not());
        let file = dir.path().join("adr/0001-x.md");
        assert_eq!(fs::read_to_string(file).expect("read"), fixed);
    }
}

#[test]
fn fixes_keep_line_endings_byte_order_mark_and_missing_final_newline() {
    let text = format!("\u{feff}{}", VALID.replace("* MongoDB", "- MongoDB"))
        .replace('\n', "\r\n")
        .replace("## Considered Options\r\n", "## Considered Options\n");
    let text = text.trim_end();
    let dir = project(&[("adr/0001-x.md", text)]);
    madrguard(dir.path())
        .args(["check", "adr", "--fix"])
        .assert()
        .stdout(predicate::str::contains("Fixed 1 problem."));
    let fixed = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert_eq!(fixed, text.replace("- MongoDB", "* MongoDB"));
}

#[test]
fn documents_without_fixes_are_not_written() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let leftover = "adr/.madrguard-0123456789abcdef.tmp";
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        ("adr/0002-y.md", &fixable),
        // Of a killed run; no document and no unexpected file.
        (leftover, "# A \n\n# B\n"),
    ]);
    let clean = dir.path().join("adr/0001-x.md");
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = fs::OpenOptions::new().write(true).open(&clean);
    file.expect("open").set_modified(long_ago).expect("time");
    let modified = |path: &Path| fs::metadata(path).expect("file").modified().expect("time");
    let expected = modified(&clean);

    madrguard(dir.path())
        .args(["check", "adr", "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Fixed 1 problem."));
    assert_eq!(modified(&clean), expected);
    let kept = fs::read_to_string(dir.path().join(leftover)).expect("read");
    assert_eq!(kept, "# A \n\n# B\n");
}

/// Runs `check adr -f json --fix`, of which a fix must fail; returns the
/// report and stderr.
fn failing_fix(dir: &Path) -> (serde_json::Value, String) {
    let assert = madrguard(dir)
        .args(["check", "adr", "-f", "json", "--fix"])
        .assert()
        .code(2);
    let output = assert.get_output();
    let report = serde_json::from_slice(&output.stdout).expect("a JSON report");
    let stderr = String::from_utf8(output.stderr.clone()).expect("UTF-8");
    (report, stderr)
}

/// The lines about single files, with the file names instead of the paths: the
/// temporary directory can have another spelling, for example on macOS.
fn statuses(lines: &str) -> Vec<String> {
    let shorten = |line: &str| {
        let line = line.strip_prefix("  ").expect("indented");
        let mut parts = line.splitn(3, '`');
        let mut next = || parts.next().expect("a path in backticks");
        let (status, path, rest) = (next(), Path::new(next()), next());
        assert!(path.is_absolute(), "{line}");
        let name = path.file_name().expect("name").to_string_lossy();
        format!("{status}{name}{rest}")
    };
    lines.lines().map(shorten).collect()
}

const TWO_HARD_LINKS: &str = "the file has 2 hard links, and replacing it would separate this \
    one from the others; the existing file is unchanged; edit it by hand, or replace the hard \
    links with copies or symbolic links";

#[test]
fn a_document_with_hard_links_is_not_fixed() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0001-x.md", &fixable), ("adr/0002-y.md", &fixable)]);
    let at = |path: &str| dir.path().join(path);
    fs::hard_link(at("adr/0001-x.md"), at("shared.md")).expect("hard link");
    let not_fixed = format!("not fixed: 0001-x.md: {TWO_HARD_LINKS}");

    // The document after the refused one is fixed nevertheless.
    let (report, message) = failing_fix(dir.path());
    let (error, files) = message.split_once(":\n").expect("a list of files");
    assert_eq!(
        error,
        "error: 1 file could not be fixed; 1 fix was already applied"
    );
    assert_eq!(statuses(files), ["fixed: 0002-y.md (1 fix)", &not_fixed]);
    assert_eq!(report["summary"]["fixes_applied"], 1);
    assert_eq!(
        report["diagnostics"][0]["location"]["path"],
        "adr/0001-x.md"
    );

    let (report, message) = failing_fix(dir.path());
    let (error, files) = message.split_once(":\n").expect("a list of files");
    assert_eq!(
        error,
        "error: 1 file could not be fixed; no fixes were applied"
    );
    assert_eq!(statuses(files), [not_fixed]);
    assert_eq!(report["summary"]["fixes_applied"], 0);

    let read = |path| fs::read_to_string(at(path)).expect("read");
    assert_eq!(read("adr/0002-y.md"), VALID);
    assert_eq!(read("adr/0001-x.md"), fixable);
    assert_eq!(read("shared.md"), fixable);
    assert_eq!(entries(&at("adr")), ["0001-x.md", "0002-y.md"]);
}

#[test]
fn a_read_only_document_is_not_fixed() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0001-x.md", &fixable), ("adr/0002-y.md", &fixable)]);
    let adr = dir.path().join("adr/0001-x.md");
    let writable = fs::metadata(&adr).expect("file").permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&adr, read_only).expect("read-only");
    if fs::OpenOptions::new().write(true).open(&adr).is_ok() {
        eprintln!("not tested: this user may write protected files");
        return;
    }
    let (_, message) = failing_fix(dir.path());
    let still_read_only = fs::metadata(&adr).expect("file").permissions().readonly();
    // Windows removes no read-only files.
    fs::set_permissions(&adr, writable).expect("writable");
    let (_, files) = message.split_once(":\n").expect("a list of files");
    let files = statuses(files);
    assert_eq!(files.len(), 2, "{message}");
    assert_eq!(files[0], "fixed: 0002-y.md (1 fix)");
    assert!(files[1].starts_with("not fixed: 0001-x.md: "), "{message}");
    assert!(
        files[1].ends_with("; the existing file is unchanged"),
        "{message}"
    );
    assert!(still_read_only);
    assert_eq!(fs::read_to_string(&adr).expect("read"), fixable);
    let other = fs::read_to_string(dir.path().join("adr/0002-y.md")).expect("read");
    assert_eq!(other, VALID);
    assert_eq!(entries(&dir.path().join("adr")), ["0001-x.md", "0002-y.md"]);
}

/// The report shows the state after the run, on stdout or in the file, and
/// stderr is the same for every format and also with `--quiet`.
#[test]
fn a_failed_fix_does_not_suppress_the_report() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0001-x.md", &fixable), ("adr/0002-y.md", &fixable)]);
    let at = |path: &str| dir.path().join(path);
    fs::hard_link(at("adr/0001-x.md"), at("shared.md")).expect("hard link");
    let check = |args: &[&str], code| {
        let assert = madrguard(dir.path())
            .args(["check", "adr"])
            .args(args)
            .assert()
            .code(code);
        let output = assert.get_output();
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).expect("UTF-8");
        (text(&output.stdout), text(&output.stderr))
    };
    let mut messages = std::collections::BTreeSet::new();
    for format in ["human", "json", "github", "errorformat", "sarif", "gitlab"] {
        for options in [&["-f", format][..], &["-f", format, "--quiet"]] {
            let mut fix = |more: &[&str]| {
                fs::write(at("adr/0002-y.md"), &fixable).expect("undo --fix");
                let (stdout, stderr) = check(&[options, &["--fix"], more].concat(), 2);
                messages.insert(stderr);
                stdout
            };
            let report = fix(&[]);
            assert_eq!(fix(&["--fail-on", "error", "-o", "report"]), "");
            let file = fs::read_to_string(at("report")).expect("report");
            fs::remove_file(at("report")).expect("remove");
            if ["json", "sarif", "gitlab"].contains(&format) {
                for text in [&report, &file] {
                    serde_json::from_str::<serde_json::Value>(text).expect("JSON");
                }
            } else {
                assert_eq!(report, file);
                // Apart from the number of fixes, the report of a run without --fix.
                let (expected, _) = check(options, 1);
                let report = report.replace("Fixed 1 problem.\n", "");
                assert_eq!(report, expected);
            }
        }
    }
    assert_eq!(messages.len(), 1, "{messages:?}");
}

#[test]
fn a_report_that_cannot_be_written_tells_about_failed_fixes() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[
        ("adr/0001-x.md", &fixable),
        ("adr/0002-y.md", &fixable),
        ("report.json", "old"),
    ]);
    let at = |path: &str| dir.path().join(path);
    fs::hard_link(at("adr/0001-x.md"), at("shared.md")).expect("hard link");
    let report = at("report.json");
    let writable = fs::metadata(&report).expect("file").permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&report, read_only).expect("read-only");
    if fs::OpenOptions::new().write(true).open(&report).is_ok() {
        eprintln!("not tested: this user may write protected files");
        return;
    }
    let assert = madrguard(dir.path())
        .args(["check", "adr", "--fix", "-o", "report.json", "--force"])
        .assert()
        .code(2)
        .stdout("");
    // Windows removes no read-only files.
    fs::set_permissions(&report, writable).expect("writable");
    let message = String::from_utf8(assert.get_output().stderr.clone()).expect("UTF-8");
    let (error, files) = message.split_once(":\n").expect("a list of files");
    assert!(error.contains("report.json"), "{message}");
    assert_eq!(
        statuses(files),
        [
            "fixed: 0002-y.md (1 fix)".to_owned(),
            format!("not fixed: 0001-x.md: {TWO_HARD_LINKS}")
        ]
    );
}

/// The explanations refer to a report, so they would mislead without one.
#[test]
fn a_report_that_cannot_be_written_is_the_only_error() {
    let dir = project(&[("adr/0001-x.md", VALID), ("report.json", "old")]);
    fs::write(dir.path().join("adr/0002-y.md"), [0xff]).expect("write");
    let report = dir.path().join("report.json");
    let writable = fs::metadata(&report).expect("file").permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&report, read_only).expect("read-only");
    if fs::OpenOptions::new().write(true).open(&report).is_ok() {
        eprintln!("not tested: this user may write protected files");
        return;
    }
    // An input that cannot be analyzed, and only skipped checks.
    let messages = [&["adr"][..], &["adr/0001-x.md", "--select", "MG503"]].map(|args| {
        let assert = madrguard(dir.path())
            .args(["check", "-f", "gitlab", "-o", "report.json", "--force"])
            .args(args)
            .assert()
            .code(2)
            .stdout("");
        String::from_utf8(assert.get_output().stderr.clone()).expect("UTF-8")
    });
    // Windows removes no read-only files.
    fs::set_permissions(&report, writable).expect("writable");
    for message in messages {
        assert!(message.starts_with("error: "), "{message}");
        assert!(message.contains("report.json"), "{message}");
        assert_eq!(message.lines().count(), 1, "{message}");
    }
}

/// Whether an input that cannot be analyzed needs fixes is unknown.
#[test]
fn inputs_that_cannot_be_analyzed_are_named_after_fixes() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0002-y.md", &fixable)]);
    fs::write(dir.path().join("adr/0001-x.md"), [0xff]).expect("write");
    let (_, message) = failing_fix(dir.path());
    let (error, files) = message.split_once(":\n").expect("a list of files");
    assert_eq!(
        error,
        "error: 1 input could not be analyzed; 1 fix was already applied"
    );
    assert_eq!(
        statuses(files),
        [
            "fixed: 0002-y.md (1 fix)",
            "not analyzed: 0001-x.md: file is not valid UTF-8"
        ]
    );
    // Without a changed file, the report says everything.
    let (_, message) = failing_fix(dir.path());
    assert_eq!(message, "");
}

/// Both paths lead to the same file: it is fixed once, and the second path does
/// not look like a change by somebody else.
#[cfg(unix)]
#[test]
fn a_document_checked_through_two_paths_is_fixed_once() {
    use std::os::unix::fs::symlink;

    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[("adr/0001-x.md", &fixable)]);
    let link = dir.path().join("0001-x.md");
    symlink("adr/0001-x.md", &link).expect("symbolic link");
    symlink("adr", dir.path().join("linked")).expect("symbolic link");
    madrguard(dir.path())
        .args(["check", "0001-x.md", "adr", "linked/0001-x.md", "--fix"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Fixed 1 problem."));
    let adr = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert_eq!(adr, VALID);
    assert!(link.is_symlink());

    // A file that cannot be fixed is named once, by the first path.
    let adr = dir.path().join("adr/0001-x.md");
    fs::write(&adr, &fixable).expect("write");
    fs::hard_link(&adr, dir.path().join("shared.md")).expect("hard link");
    let assert = madrguard(dir.path())
        .args(["check", "linked/0001-x.md", "adr", "0001-x.md", "--fix"])
        .assert()
        .code(2);
    let message = String::from_utf8(assert.get_output().stderr.clone()).expect("UTF-8");
    let (error, files) = message.split_once(":\n").expect("a list of files");
    assert!(
        error.starts_with("error: 1 file could not be fixed; "),
        "{message}"
    );
    assert_eq!(
        statuses(files),
        [format!("not fixed: 0001-x.md: {TWO_HARD_LINKS}")]
    );
}

/// A limit of the file size makes the operating system refuse a part of the
/// document, like a full disk.
#[cfg(unix)]
#[test]
fn an_incomplete_document_never_appears() {
    let long = VALID.replace("* PostgreSQL", "- PostgreSQL") + &"More text.\n".repeat(500);
    let dir = project(&[("adr/0001-x.md", &long)]);
    // Without the trap, exceeding the limit kills the process.
    let script = "trap '' XFSZ; ulimit -f 1; exec \"$0\" check adr --fix";
    Command::new("sh")
        .current_dir(dir.path())
        .args(["-c", script])
        .arg(assert_cmd::cargo::cargo_bin!("madrguard"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "a temporary file cannot be written in its directory",
        ));
    let adr = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert_eq!(adr, long);
    assert_eq!(entries(&dir.path().join("adr")), ["0001-x.md"]);
}

#[test]
fn organization_rules_use_the_full_directory_inventory() {
    let dir = project(&[
        ("adr/0001-a.md", VALID),
        ("adr/0003-b.md", VALID),
        ("adr/notes.txt", "x"),
        ("adr/README.md", "# ADRs\n"),
        ("adr/images/x.png", "png"),
        ("madrguard.toml", "[files]\nexclude = [\"**/README.md\"]\n"),
    ]);
    madrguard(dir.path())
        .args(["check", "adr", "--format", "errorformat", "--select", "MG5"])
        .assert()
        .code(1)
        .stdout("adr/0003-b.md:1:1: warning: [MG504] ADR number 0002 is missing before `adr/0003-b.md`\nadr/notes.txt:1:1: warning: [MG505] unexpected file `notes.txt` in ADR directory `adr`\n");
    // A single file does not trigger directory-level rules.
    madrguard(dir.path())
        .args(["check", "adr/0003-b.md", "--select", "MG5"])
        .assert()
        .code(0);
}

#[test]
fn unknown_directory_listings_are_skipped_checks() {
    let dir = project(&[("adr/0003-a.md", VALID)]);
    let check = |args: &[&str], code: i32| {
        let output = madrguard(dir.path())
            .args(["check", "--select", "MG503,MG504,MG505"])
            .args(args)
            .write_stdin(VALID)
            .assert()
            .code(code)
            .get_output()
            .stdout
            .clone();
        String::from_utf8(output).expect("UTF-8")
    };
    let json = |args: &[&str], code: i32| -> serde_json::Value {
        serde_json::from_str(&check(&[args, &["--format", "json"]].concat(), code))
            .expect("valid json")
    };

    let report = json(&["adr/0003-a.md"], 2);
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(report["summary"]["skipped"], 3);
    let skipped = report["skipped"].as_array().expect("array");
    let ids: Vec<_> = skipped.iter().map(|s| &s["rule_id"]).collect();
    assert_eq!(ids, ["MG503", "MG504", "MG505"]);
    for skip in skipped {
        assert_eq!(skip["location"], serde_json::json!({ "path": "adr" }));
        assert_eq!(
            skip["reason"],
            "the complete listing of directory `adr` is unknown"
        );
    }

    // The listing of a directory argument is known, also from above.
    for argument in ["adr", "."] {
        let report = json(&[argument], 1);
        assert_eq!(report["skipped"], serde_json::json!([]));
        assert_eq!(report["diagnostics"][0]["rule_id"], "MG503");
    }

    // Standard input, with and without a file name.
    let report = json(&["-", "--stdin-filename", "adr/0003-a.md"], 2);
    assert_eq!(report["skipped"][0]["location"]["path"], "adr");
    let report = json(&["-"], 2);
    assert_eq!(report["skipped"][0]["location"]["path"], "stdin.md");
    assert_eq!(report["skipped"].as_array().map(Vec::len), Some(3));

    let human = check(&["adr/0003-a.md"], 2);
    assert!(human.contains("3 checks could not be performed"), "{human}");
    let verbose = check(&["adr/0003-a.md", "--verbose"], 2);
    assert!(
        verbose.contains("adr: skipped MG504: the complete listing of directory `adr` is unknown"),
        "{verbose}"
    );
    for input in ["adr/0003-a.md", "-"] {
        let sarif = check(&[input, "--format", "sarif"], 2);
        let sarif = serde_json::from_str(&sarif).expect("valid json");
        assert_valid_sarif(&sarif);
        let run = &sarif["runs"][0];
        assert_eq!(run["results"], serde_json::json!([]));
        let notes = &run["invocations"][0]["toolExecutionNotifications"];
        assert_eq!(notes.as_array().map(Vec::len), Some(3));
    }
    for format in ["github", "errorformat"] {
        assert!(!check(&["adr/0003-a.md", "--format", format], 2).contains("MG50"));
    }
    assert_eq!(
        check(&["adr/0003-a.md", "--format", "gitlab"], 2).trim(),
        "[]"
    );
}

#[test]
fn links_and_paths_with_spaces_and_case() {
    let text = format!(
        "{VALID}\nSee ![a](img/a%20b.png), ![b](<img/a b.png>), [c](img/A%20B.png) and [d](/README.md).\n"
    );
    let dir = project(&[
        ("adr/0001-x.md", &text),
        ("adr/img/a b.png", "png"),
        ("README.md", "# R\n"),
    ]);
    madrguard(dir.path())
        .args([
            "check",
            "adr/0001-x.md",
            "--format",
            "errorformat",
            "--select",
            "MG3",
        ])
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains("[MG301] link target `img/A%20B.png` does not exist")
                .and(predicate::str::contains("MG303").not()),
        );
}

#[test]
fn due_reviews_are_reported_for_the_given_date() {
    let text = VALID.replace("---\n\n#", "review-date: 2025-06-01\n---\n\n#");
    let dir = project(&[("adr/0001-x.md", &text)]);
    let due = "adr/0001-x.md:4:14: info[MG207] this decision is due for review since 2025-06-01";
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr"])
            .args(args)
            .assert()
    };
    check(&["--today", "2025-05-31"])
        .code(0)
        .stdout(predicate::str::contains("MG207").not());
    // An info by default: visible, but the run passes.
    check(&["--today", "2025-06-01"])
        .code(0)
        .stdout(predicate::str::contains(due));
    check(&["--today", "2025-06-01", "--fail-on", "info"]).code(1);
    // The system clock is the default.
    check(&[]).code(0).stdout(predicate::str::contains(due));
    // Recording the review completes it; the review date stays.
    let done = text.replace("review-date:", "last-reviewed: 2025-06-03\nreview-date:");
    fs::write(dir.path().join("adr/0001-x.md"), done).expect("write");
    check(&[])
        .code(0)
        .stdout(predicate::str::contains("MG207").not());
    check(&["--today", "01.06.2025"])
        .code(2)
        .stderr(predicate::str::contains("YYYY-MM-DD"));
}

#[test]
fn metadata_policies() {
    let policy = r#"
[[metadata.fields]]
name = "team"
required = true
values = ["platform", "web"]

[[metadata.fields]]
name = "ticket"
pattern = "[A-Z]+-[0-9]+"
required_when = { status = ["accepted"], paths = ["adr/**"] }
"#;
    let bad = VALID.replace("date:", "team: ops\ndate:");
    let good = VALID.replace("date:", "team: web\nticket: ARCH-1\ndate:");
    let dir = project(&[
        ("madrguard.toml", policy),
        ("adr/0001-a.md", &good),
        ("adr/0002-b.md", &bad),
    ]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains(
                "adr/0002-b.md:2:1: warning[MG208] required metadata field `ticket` is missing",
            )
            .and(predicate::str::contains(
                "adr/0002-b.md:3:7: warning[MG209] `ops` is not an allowed value",
            ))
            .and(predicate::str::contains("0001-a.md").not()),
        );
    // The severity is configurable per rule.
    let lenient = format!("[severity]\nMG208 = \"info\"\nMG209 = \"info\"\n{policy}");
    fs::write(dir.path().join("madrguard.toml"), lenient).expect("write");
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(0);
    // A single document from stdin needs no other ADRs.
    madrguard(dir.path())
        .args(["check", "-", "--stdin-filename", "adr/0003-c.md"])
        .write_stdin(bad)
        .assert()
        .code(0)
        .stdout(predicate::str::contains("info[MG208]"));
    fs::write(
        dir.path().join("madrguard.toml"),
        policy.replace("[A-Z]+-", "[A-Z"),
    )
    .expect("write");
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid pattern"));
}

#[test]
fn config_discovery_and_root() {
    let dir = project(&[
        ("docs/madrguard.toml", "[lint]\nignore = [\"MG109\"]\n"),
        ("docs/adr/0001-x.md", &format!("{VALID}\n# Extra\n")),
    ]);
    // Configuration is found upwards from the checked path; its directory becomes the root.
    madrguard(dir.path())
        .args(["check", "docs/adr"])
        .assert()
        .code(0);
    madrguard(&dir.path().join("docs/adr"))
        .args(["check", "."])
        .assert()
        .code(0);
    // An explicit --config takes precedence; --root outside the path is an error.
    fs::write(dir.path().join("strict.toml"), "").expect("write");
    madrguard(dir.path())
        .args(["check", "docs/adr", "--config", "strict.toml"])
        .assert()
        .code(1);
    madrguard(dir.path())
        .args(["check", "docs/adr", "--root", "docs/adr/.."])
        .assert()
        .code(0);
    let other = tempfile::tempdir().expect("tempdir");
    madrguard(dir.path())
        .args(["check", "docs/adr", "--root"])
        .arg(other.path())
        .assert()
        .code(2)
        .stderr(predicate::str::contains("outside the project root"));
}

#[test]
fn rules_and_explain_commands() {
    let dir = tempfile::tempdir().expect("tempdir");
    madrguard(dir.path())
        .arg("rules")
        .assert()
        .code(0)
        .stdout(predicate::str::contains("MG101  missing-title"))
        .stdout(predicate::str::contains("[fixable]"));
    let json = madrguard(dir.path())
        .args(["rules", "--format", "json"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let rules: serde_json::Value = serde_json::from_slice(&json).expect("json");
    assert!(rules.as_array().is_some_and(|r| r.len() >= 30));
    madrguard(dir.path())
        .args(["explain", "missing-justification"])
        .assert()
        .code(0)
        .stdout(
            predicate::str::contains("MG108 missing-justification")
                .and(predicate::str::contains("madrlint:         MADR04")),
        );
    madrguard(dir.path())
        .arg("--version")
        .assert()
        .code(0)
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
    madrguard(dir.path())
        .arg("--help")
        .assert()
        .code(0)
        .stdout(predicate::str::contains("check"));
    madrguard(dir.path())
        .args(["check", "--help"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Exit codes"));
}

/// The IDs that `rules` lists with the given arguments, for each format.
fn listed_rules(dir: &Path, arguments: &[&str]) -> [Vec<String>; 3] {
    let run = |format| {
        let output = madrguard(dir)
            .arg("rules")
            .args(arguments)
            .args(["--format", format])
            .assert()
            .code(0)
            .stderr("")
            .get_output()
            .stdout
            .clone();
        String::from_utf8(output).expect("UTF-8")
    };
    let table = run("human");
    let human = table.lines().skip(1).map(|line| line[..5].to_owned());
    let json: Vec<serde_json::Value> = serde_json::from_str(&run("json")).expect("array");
    let json = json
        .iter()
        .map(|r| r["id"].as_str().expect("ID").to_owned());
    let markdown = run("markdown");
    let sections: Vec<String> = markdown
        .lines()
        .filter_map(|line| line.strip_prefix("## MG"))
        .map(|rest| format!("MG{}", &rest[..3]))
        .collect();
    let rows: Vec<String> = markdown
        .lines()
        .filter_map(|line| line.strip_prefix("| [MG"))
        .map(|rest| format!("MG{}", &rest[..3]))
        .collect();
    assert_eq!(rows, sections);
    [human.collect(), json.collect(), sections]
}

#[test]
fn rules_lists_what_the_selectors_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mg3 = ["MG301", "MG302", "MG303", "MG304", "MG305"];
    for (selectors, expected) in [
        (&["MG3"][..], &mg3[..]),
        (&["mg301"], &["MG301"]),
        (&["missing-title"], &["MG101"]),
        // Commas as in `check --select`, also together with spaces.
        (
            &["MG402,missing-title", "MG301"],
            &["MG101", "MG301", "MG402"],
        ),
        // Each rule once and in registry order, even if selectors overlap.
        (
            &["MG402", "MG305", "MG3", "broken-external-link", "MG101"],
            &[
                "MG101", "MG301", "MG302", "MG303", "MG304", "MG305", "MG402",
            ],
        ),
    ] {
        for listed in listed_rules(dir.path(), selectors) {
            assert_eq!(listed, expected, "{selectors:?}");
        }
    }
    let [all, ..] = listed_rules(dir.path(), &[]);
    let [prefix, ..] = listed_rules(dir.path(), &["MG"]);
    assert_eq!(all, prefix);
    // The text names the command that produces this list.
    madrguard(dir.path())
        .args(["rules", "-f", "markdown", "MG3", " missing-title "])
        .assert()
        .stdout(predicate::str::contains(
            "Generated by `madrguard rules MG3 missing-title --format markdown`.",
        ));
}

#[test]
fn unknown_rules_are_explained() {
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        (
            "good.toml",
            "[lint]\nselect = [\"MG\"]\nignore = [\"MG101\"]\n",
        ),
        ("select.toml", "[lint]\nselect = [\"MG999\"]\n"),
        ("ignore.toml", "[lint]\nignore = [\"missing-titel\"]\n"),
        ("severity.toml", "[severity]\nmissing-titel = \"info\"\n"),
    ]);
    let title = "(did you mean `missing-title`?)";
    let all = "; run `madrguard rules` to list all rules";
    let selector = "error: unknown rule selector";
    let typo = format!("{selector} `missing-titel`");
    let in_file = |file: &str, error: &str| format!("{file}: {}", &error["error: ".len()..]);
    let in_ignore = in_file("ignore.toml", &format!("{typo} in `lint.ignore` {title}\n"));
    let in_select = in_file(
        "select.toml",
        &format!("{selector} `MG999` in `lint.select`\n"),
    );
    let in_severity = in_file("severity.toml", &format!("{typo} in `severity` {title}\n"));
    let several = |prefix: &str, count: usize| {
        format!(
            "error: `{prefix}` matches {count} rules, but `explain` takes one; \
             run `madrguard rules {prefix}` to list them\n"
        )
    };
    let [mg1, ..] = listed_rules(dir.path(), &["MG1"]);
    let [every, ..] = listed_rules(dir.path(), &[]);
    for (arguments, expected) in [
        // Options are named as such, whatever the file contains.
        (
            &["check", "adr", "--ignore", "missing-titel"][..],
            format!("{typo} in `--ignore` {title}\n"),
        ),
        (
            &["check", "adr", "--select", "MG999"],
            format!("{selector} `MG999` in `--select`\n"),
        ),
        (
            &[
                "check",
                "adr",
                "--config",
                "good.toml",
                "--ignore",
                "MG102,missing-titel",
            ],
            format!("{typo} in `--ignore` {title}\n"),
        ),
        // The file keeps its path and key, whatever the options contain.
        (
            &[
                "check",
                "adr",
                "--config",
                "ignore.toml",
                "--ignore",
                "MG101",
            ],
            in_ignore,
        ),
        (
            &[
                "check",
                "adr",
                "--config",
                "select.toml",
                "--select",
                "MG101",
            ],
            in_select,
        ),
        (
            &[
                "check",
                "adr",
                "--config",
                "severity.toml",
                "--ignore",
                "MG101",
            ],
            in_severity,
        ),
        // One unknown selector among valid ones is an error.
        (
            &["rules", "MG3", "missing-titel"],
            format!("{typo} {title}{all}\n"),
        ),
        (
            &["rules", "MG999", "MG3", "--format", "json"],
            format!("{selector} `MG999`{all}\n"),
        ),
        (
            &["rules", "MG3,MG999"],
            format!("{selector} `MG999`{all}\n"),
        ),
        (&["rules", ""], format!("{selector} ``{all}\n")),
        (
            &["explain", "missing-titel"],
            format!("error: unknown rule `missing-titel` {title}{all}\n"),
        ),
        (
            &["explain", "MG999"],
            format!("error: unknown rule `MG999`{all}\n"),
        ),
        (&["explain", ""], format!("error: unknown rule ``{all}\n")),
        // A prefix is never explained.
        (&["explain", "MG1"], several("MG1", mg1.len())),
        (&["explain", " mg "], several("mg", every.len())),
        (
            &["explain", " mg101"],
            format!("error: unknown rule ` mg101` (did you mean `MG101`?){all}\n"),
        ),
    ] {
        madrguard(dir.path())
            .args(arguments)
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::ends_with(expected));
    }
    madrguard(dir.path())
        .args(["explain", "mg108"])
        .assert()
        .code(0)
        .stdout(predicate::str::starts_with("MG108 missing-justification"));
}

#[test]
fn rule_reference_documentation_is_up_to_date() {
    let generated = madrguard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .args(["rules", "--format", "markdown"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/rules/README.md");
    let committed = fs::read_to_string(&docs)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == String::from_utf8_lossy(&generated),
        "docs/rules/README.md is outdated; regenerate it with `cargo run -p madrguard-cli -- rules --format markdown > docs/rules/README.md`"
    );
}

/// A minimal HTTP server on 127.0.0.1 answering 200 for `/ok` and 404 otherwise.
/// It ends after the given number of requests and returns their request lines.
#[expect(
    clippy::disallowed_types,
    reason = "the link check needs a local server to talk to; only this test helper listens"
)]
fn serve(requests: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let handle = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for stream in listener.incoming().take(requests) {
            let Ok(mut stream) = stream else { continue };
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let status = if line.contains(" /ok ") {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            lines.push(line.trim_end().to_owned());
        }
        lines
    });
    (base, handle)
}

#[test]
fn external_links_are_opt_in_and_private_hosts_blocked_by_default() {
    let (base, handle) = serve(3);
    let text = format!("{VALID}\nSee [ok]({base}/ok#section) and [gone]({base}/gone).\n");
    let dir = project(&[("adr/0001-x.md", &text)]);
    // Network checks are off by default.
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(0);
    // Opted in, but loopback addresses are refused: skipped, not failed.
    madrguard(dir.path())
        .args(["check", "adr", "--check-links", "--verbose"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("private or loopback address"));
    // Explicitly allowed: HEAD /ok -> 200, HEAD /gone -> 404 -> GET /gone -> 404.
    fs::write(
        dir.path().join("madrguard.toml"),
        "[links]\nallow_private_hosts = true\nmax_retries = 0\n",
    )
    .expect("config");
    madrguard(dir.path())
        .args(["check", "adr", "--check-links", "--format", "errorformat"])
        .assert()
        .code(1)
        .stdout(
            predicate::str::contains("adr/0001-x.md:21:").and(predicate::str::contains(format!(
                "[MG305] external link `{base}/gone` is broken: invalid (HTTP 404)"
            ))),
        )
        .stdout(predicate::str::contains("/ok").not());
    handle.join().expect("server");
}

/// Sends a request that marks a point in the lines recorded by [`serve`].
fn mark(base: &str) {
    let mut stream =
        std::net::TcpStream::connect(base.trim_start_matches("http://")).expect("connect");
    stream
        .write_all(b"GET /marker HTTP/1.1\r\n\r\n")
        .expect("send");
    // Wait for the answer, so that the marker precedes later requests.
    let mut line = String::new();
    let _ = BufReader::new(&stream).read_line(&mut line);
}

#[test]
fn no_check_links_sends_no_request() {
    let (base, handle) = serve(2);
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL") + &format!("\nSee <{base}/ok>.\n");
    let dir = project(&[
        ("adr/0001-x.md", &fixable),
        (
            "madrguard.toml",
            "[links]\nnetwork = true\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
    ]);
    let adr = dir.path().join("adr/0001-x.md");
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr"])
            .args(args)
            .assert()
    };
    for args in [
        &["--no-check-links", "--fail-on", "error"][..],
        &["--no-check-links", "--fix"],
        &["--check-links", "--no-check-links", "--fix"],
    ] {
        fs::write(&adr, &fixable).expect("write");
        check(args)
            .code(0)
            .stderr(predicate::str::contains("Checking").not());
        let fixed = fs::read_to_string(&adr).expect("read") != fixable;
        assert_eq!(fixed, args.contains(&"--fix"), "{args:?}");
    }
    // The server answers in order: requests sent so far would precede the marker.
    mark(&base);
    // Without the option, the same project uses the network.
    check(&[]).code(0);
    assert_eq!(
        handle.join().expect("server"),
        ["GET /marker HTTP/1.1", "HEAD /ok HTTP/1.1"]
    );
}

#[test]
fn check_links_overrides_a_configuration_that_disables_them() {
    let (base, handle) = serve(3);
    let dir = project(&[
        ("adr/0001-x.md", &format!("{VALID}\nSee <{base}/ok>.\n")),
        (
            "madrguard.toml",
            "[links]\nnetwork = false\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
    ]);
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr"])
            .args(args)
            .assert()
            .code(0);
    };
    check(&[]);
    check(&["--check-links", "--no-check-links"]);
    mark(&base);
    check(&["--check-links"]);
    check(&["--no-check-links", "--check-links"]);
    assert_eq!(
        handle.join().expect("server"),
        [
            "GET /marker HTTP/1.1",
            "HEAD /ok HTTP/1.1",
            "HEAD /ok HTTP/1.1"
        ]
    );
}

/// Announces the requests unless `--quiet` is given, and sends them only in the
/// final analysis, not in the passes of `--fix`.
#[test]
fn external_links_are_announced_and_checked_once_after_all_fixes() {
    let (base, handle) = serve(3);
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL") + &format!("\nSee <{base}/ok>.\n");
    let dir = project(&[
        ("adr/0001-x.md", &fixable),
        (
            "madrguard.toml",
            "[links]\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
    ]);
    let fix = |args: &[&str], progress: &'static str| {
        fs::write(dir.path().join("adr/0001-x.md"), &fixable).expect("write");
        madrguard(dir.path())
            .args(["check", "adr", "--check-links", "--fix"])
            .args(args)
            .assert()
            .code(0)
            .stderr(progress);
        let fixed = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
        assert!(fixed.contains("* PostgreSQL"));
    };
    fix(&[], "Checking 1 external link...\n");
    mark(&base);
    fix(&["--quiet"], "");
    assert_eq!(
        handle.join().expect("server"),
        [
            "HEAD /ok HTTP/1.1",
            "GET /marker HTTP/1.1",
            "HEAD /ok HTTP/1.1"
        ]
    );
}

#[test]
fn local_link_findings_do_not_depend_on_no_check_links() {
    // HEAD and GET of the broken link, by the run without the option.
    let (base, handle) = serve(2);
    let text = format!(
        "{VALID}\nSee [a](missing.md), [b](#missing), [c](/missing.md), \
         [d](C:/missing.md) and [e]({base}/gone).\n"
    );
    let dir = project(&[
        ("adr/0001-x.md", &text),
        (
            "madrguard.toml",
            "[links]\nnetwork = true\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
    ]);
    let findings = |args: &[&str]| {
        let assert = madrguard(dir.path())
            .args(["check", "adr", "--format", "json"])
            .args(args)
            .assert()
            .code(1);
        let report: serde_json::Value =
            serde_json::from_slice(&assert.get_output().stdout).expect("valid json");
        report["diagnostics"].as_array().expect("array").clone()
    };
    let rules = |findings: &[serde_json::Value]| {
        let mut rules: Vec<_> = findings
            .iter()
            .map(|d| d["rule_id"].as_str().expect("rule").to_owned())
            .collect();
        rules.sort();
        rules
    };
    let without = findings(&["--no-check-links"]);
    let mut with = findings(&[]);
    assert_eq!(rules(&with), ["MG301", "MG302", "MG303", "MG304", "MG305"]);
    with.retain(|d| d["rule_id"] != "MG305");
    assert_eq!(without, with);
    handle.join().expect("server");
}

#[test]
fn config_discovery_stops_at_the_git_repository_boundary() {
    // An outer project whose configuration would match nothing in the inner
    // repository and would hide the inner document's MG109.
    let outer = project(&[
        (
            "madrguard.toml",
            "[lint]\nignore = [\"MG109\"]\n\n[files]\ninclude = [\"docs/decisions/**/*.md\"]\n",
        ),
        ("vendor/inner/adr/0001-x.md", &format!("{VALID}\n# Extra\n")),
    ]);
    let inner = outer.path().join("vendor/inner");
    fs::create_dir(inner.join(".git")).expect("git marker");
    for cwd in [outer.path(), inner.as_path()] {
        madrguard(cwd)
            .arg("check")
            .arg(inner.join("adr"))
            .args(["--format", "json"])
            .assert()
            .code(1)
            .stdout(
                predicate::str::contains("\"documents_checked\": 1")
                    .and(predicate::str::contains("MG109")),
            );
    }
    // A `.git` file (worktree or submodule) is a boundary as well.
    fs::remove_dir(inner.join(".git")).expect("remove marker");
    fs::write(inner.join(".git"), "gitdir: ../../.git/modules/inner\n").expect("write");
    madrguard(outer.path())
        .args(["check", "vendor/inner/adr"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("MG109"));
}

/// All orders of `items`.
fn permutations<'a>(items: &[&'a str]) -> Vec<Vec<&'a str>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            all.push(tail);
        }
    }
    all
}

/// Runs `check` with every order of `paths`, expects the same result each time
/// and returns exit code, stdout and stderr.
fn check_permutations(dir: &Path, paths: &[&str], args: &[&str]) -> (i32, String, String) {
    let mut results = permutations(paths).into_iter().map(|paths| {
        let assert = madrguard(dir).arg("check").args(paths).args(args).assert();
        let output = assert.get_output();
        (
            output.status.code().expect("exit code"),
            String::from_utf8(output.stdout.clone()).expect("UTF-8"),
            String::from_utf8(output.stderr.clone()).expect("UTF-8"),
        )
    });
    let first = results.next().expect("one permutation");
    for other in results {
        assert_eq!(first, other, "{paths:?} {args:?}");
    }
    first
}

/// The example of issue #9: `a` has a configuration, `b` has none, and both
/// have a fixable finding and an external link.
fn two_projects(link: &str) -> TempDir {
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL") + &format!("\nSee <{link}>.\n");
    project(&[
        ("a/madrguard.toml", "[lint]\nignore = [\"MG401\"]\n"),
        ("a/adr/0001-x.md", &text),
        ("b/adr/0001-x.md", &text),
        (
            "all.toml",
            "[links]\nallow_private_hosts = true\nmax_retries = 0\n",
        ),
        ("report.json", "old"),
    ])
}

#[test]
fn paths_of_different_projects_conflict_in_any_order() {
    let dir = two_projects("http://127.0.0.1:9/x");
    // The program sees the resolved current directory (macOS: `/private/var`).
    let root = if cfg!(windows) {
        dir.path().to_path_buf()
    } else {
        dir.path().canonicalize().expect("resolve")
    };
    let at = |path: &str| {
        let path = path
            .split('/')
            .fold(root.clone(), |dir, name| dir.join(name));
        path.display().to_string()
    };
    let expected = format!(
        "error: the paths belong to different projects, but one run checks a single project:\n  \
         project root `{}`, no configuration file:\n    `{}`\n  \
         project root `{}`, configuration `{}`:\n    `{}`\n\
         run madrguard separately for each project, or pass --config together with a --root \
         that contains all paths\n",
        root.display(),
        at("b/adr"),
        at("a"),
        at("a/madrguard.toml"),
        at("a/adr"),
    );
    let absolute = at("b/adr");
    for paths in [
        &["a/adr", "b/adr"][..],
        &["a/adr", "b/adr", "a/adr"],
        &["./a/adr", "b/../b/adr/", &absolute],
    ] {
        for args in [
            &[][..],
            &["--quiet", "--allow-empty", "-f", "json"],
            &["--fix"],
            &["-o", "new.json", "--fix"],
            &["-o", "report.json", "--force", "--fix"],
        ] {
            let result = check_permutations(dir.path(), paths, args);
            assert_eq!(result, (2, String::new(), expected.clone()));
        }
    }
    let read = |path: &str| fs::read_to_string(dir.path().join(path)).expect("read");
    assert!(read("a/adr/0001-x.md").contains("- PostgreSQL"));
    assert!(read("b/adr/0001-x.md").contains("- PostgreSQL"));
    assert_eq!(read("report.json"), "old");
    assert!(!dir.path().join("new.json").exists());
}

#[test]
fn conflicts_are_found_before_network_access() {
    let (base, handle) = serve(1);
    let dir = two_projects(&format!("{base}/ok"));
    // Without the conflict, either configuration would allow the request.
    for config in ["a/madrguard.toml", "b/madrguard.toml"] {
        fs::copy(dir.path().join("all.toml"), dir.path().join(config)).expect("copy");
    }
    let (code, _, stderr) = check_permutations(dir.path(), &["a", "b"], &["--check-links"]);
    assert_eq!(code, 2);
    assert!(!stderr.contains("Checking"), "{stderr}");
    // The server answers in order: the first request is the marker.
    let mut stream =
        std::net::TcpStream::connect(base.trim_start_matches("http://")).expect("connect");
    stream
        .write_all(b"GET /marker HTTP/1.1\r\n\r\n")
        .expect("send");
    assert_eq!(handle.join().expect("server"), ["GET /marker HTTP/1.1"]);
}

#[test]
fn explicit_configuration_and_root_resolve_conflicts() {
    let dir = two_projects("http://127.0.0.1:9/x");
    let both = ["a/adr", "b/adr"];
    let check = |args: &[&str]| check_permutations(dir.path(), &both, args);
    for args in [
        &["--config", "all.toml", "--root", ".", "-f", "errorformat"][..],
        &["--config", "all.toml", "-f", "errorformat"],
    ] {
        let (code, stdout, _) = check(args);
        assert_eq!(code, 1, "{stdout}");
        assert!(stdout.contains("a/adr/0001-x.md:") && stdout.contains("b/adr/0001-x.md:"));
    }
    // Neither option makes paths outside the root acceptable.
    for args in [
        &["--config", "a/madrguard.toml"][..],
        &["--config", "all.toml", "--root", "a"],
        &["--root", "a"],
    ] {
        let (code, _, stderr) = check(args);
        assert_eq!(code, 2);
        assert!(stderr.contains("is outside the project root"), "{stderr}");
    }
    // The root alone does not decide which configuration applies.
    let (code, _, stderr) = check(&["--root", "."]);
    assert_eq!(code, 2);
    assert!(stderr.contains("different projects"), "{stderr}");
}

#[test]
fn paths_of_one_project_work_in_any_order() {
    let marker = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[
        ("adr/0001-x.md", &marker),
        ("docs/adr/0001-y.md", VALID),
        ("a/madrguard.toml", "[lint]\nignore = [\"MG401\"]\n"),
        ("a/adr/0001-x.md", &marker),
        ("a/more/0001-x.md", &marker),
    ]);
    // No configuration, one repository; directories and files, with duplicates.
    let paths = ["adr", "docs/adr/0001-y.md", "docs", "./adr/0001-x.md"];
    let (code, stdout, _) = check_permutations(dir.path(), &paths, &["-f", "json"]);
    assert_eq!(code, 1);
    assert!(stdout.contains("\"documents_checked\": 2"), "{stdout}");
    // One configuration.
    let paths = ["a/adr", "a/more/0001-x.md", "a"];
    let (code, stdout, _) = check_permutations(dir.path(), &paths, &[]);
    assert_eq!(code, 0, "{stdout}");
    // Other errors do not depend on the order either.
    let (code, _, stderr) = check_permutations(dir.path(), &["a", "typo", "gone"], &[]);
    assert_eq!(code, 2);
    assert!(stderr.contains("gone` does not exist"), "{stderr}");
}

#[test]
fn no_files_to_check_is_an_error_unless_allowed() {
    let dir = project(&[
        (
            "madrguard.toml",
            "[files]\ninclude = [\"docs/decisions/**/*.md\"]\n",
        ),
        ("adr/0001-x.md", VALID),
    ]);
    fs::create_dir(dir.path().join("empty")).expect("mkdir");
    for path in ["adr", "empty"] {
        madrguard(dir.path())
            .args(["check", path])
            .assert()
            .code(2)
            .stdout("")
            .stderr(
                predicate::str::contains("no ADR files found to check")
                    .and(predicate::str::contains("madrguard.toml"))
                    .and(predicate::str::contains("--allow-empty")),
            );
    }
    madrguard(dir.path())
        .args(["check", "empty", "--allow-empty"])
        .assert()
        .code(0)
        .stderr(predicate::str::contains(
            "warning: no ADR files found to check",
        ));
    madrguard(dir.path())
        .args(["check", "empty", "--allow-empty", "--quiet"])
        .assert()
        .code(0)
        .stderr("");
}

/// A project with a fixable violation of MG401, and `lint` as its `[lint]`
/// section.
fn project_with_lint(lint: &str) -> TempDir {
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL");
    project(&[
        ("adr/0001-x.md", &text),
        ("madrguard.toml", &format!("[lint]\n{lint}\n")),
    ])
}

// A case of the next test: the `[lint]` section, the arguments, and the parts
// that the message must and must not contain.
type Lint = &'static str;
type Args = &'static [&'static str];
type Expected = &'static [&'static str];
type Unexpected = &'static [&'static str];

#[test]
fn runs_without_active_rules_are_rejected() {
    const FILE: &str = "madrguard.toml`";
    let cases: &[(Lint, Args, Expected, Unexpected)] = &[
        // The three invocations of issue #6.
        (
            "ignore = [\"MG401\"]",
            &["--select", "MG401"],
            &["`--select MG401`", "`lint.ignore` (MG401) in `", FILE],
            &["--ignore"],
        ),
        (
            "",
            &["--select", "MG401", "--ignore", "MG4"],
            &["`--select MG401`", "`--ignore MG4`"],
            &["lint.", FILE],
        ),
        (
            "",
            &["--ignore", "MG"],
            &["the default selection (MG)", "`--ignore MG`"],
            &["--select", "lint.", FILE],
        ),
        // Both origins are responsible.
        (
            "ignore = [\"MG401\"]",
            &["--select", "MG4", "--ignore", "MG402"],
            &["`--ignore MG402` and `lint.ignore` (MG401) in `", FILE],
            &[],
        ),
        // Ignores that do not contribute are not blamed.
        (
            "ignore = [\"MG113\"]",
            &["--select", "list-marker", "--ignore", "MG2,MG401"],
            &["`--select list-marker`", "`--ignore MG401`"],
            &["lint.", "MG2", FILE],
        ),
        // The configuration file alone.
        (
            "ignore = [\"MG\"]",
            &[],
            &[
                "the default selection (MG)",
                "`lint.ignore` (MG) in `",
                FILE,
            ],
            &["--select", "--ignore"],
        ),
        (
            "select = [\"MG1\", \"MG401\"]\nignore = [\"MG4\", \"MG1\"]",
            &[],
            &[
                "`lint.select` (MG1,MG401) in `",
                "`lint.ignore` (MG4,MG1) in `",
            ],
            &["--select", "--ignore"],
        ),
        (
            "select = []",
            &["--ignore", "MG1"],
            &["`lint.select` in `", FILE, "is empty"],
            &["--ignore", "cancelled"],
        ),
    ];
    for (lint, args, expected, unexpected) in cases {
        let dir = project_with_lint(lint);
        let adr = dir.path().join("adr/0001-x.md");
        let before = fs::read(&adr).expect("read");
        // Options that must not change the result; `.git` has no ADRs.
        for (path, extra) in [
            ("adr", &[][..]),
            ("adr", &["--allow-empty", "--quiet"]),
            ("adr", &["--fix"]),
            ("adr", &["--format", "json", "--output", "report.json"]),
            (".git", &["--allow-empty"]),
            ("-", &["--stdin-filename", "adr/0001-x.md"]),
        ] {
            let assert = madrguard(dir.path())
                .args(["check", path])
                .args(*args)
                .args(extra)
                .write_stdin(VALID)
                .assert()
                .code(2)
                .stdout("");
            let stderr = String::from_utf8_lossy(&assert.get_output().stderr).into_owned();
            let context = format!("{lint} {args:?} {extra:?}: {stderr}");
            assert!(stderr.starts_with("error: no rule is active"), "{context}");
            assert_eq!(stderr.lines().count(), 1, "{context}");
            assert!(expected.iter().all(|s| stderr.contains(s)), "{context}");
            assert!(!unexpected.iter().any(|s| stderr.contains(s)), "{context}");
            assert_eq!(fs::read(&adr).expect("read"), before, "{context}");
            assert!(!dir.path().join("report.json").exists(), "{context}");
        }
    }
}

#[test]
fn runs_without_active_rules_access_no_network() {
    let (base, handle) = serve(1);
    let dir = project(&[
        ("adr/0001-x.md", &format!("{VALID}\nSee <{base}/ok>.\n")),
        (
            "madrguard.toml",
            "[lint]\nignore = [\"MG305\"]\n\n[links]\nallow_private_hosts = true\n",
        ),
    ]);
    madrguard(dir.path())
        .args(["check", "adr", "--check-links", "--select", "MG305"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("Checking").not());
    // The server answers in order: the first request is the marker.
    let mut stream =
        std::net::TcpStream::connect(base.trim_start_matches("http://")).expect("connect");
    stream
        .write_all(b"GET /marker HTTP/1.1\r\n\r\n")
        .expect("send");
    assert_eq!(handle.join().expect("server"), ["GET /marker HTTP/1.1"]);
}

#[test]
fn selections_with_an_active_rule_still_run() {
    let dir = project_with_lint("select = []\nignore = [\"MG402\"]");
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr"])
            .args(args)
            .assert()
    };
    // `--select` replaces an empty `lint.select`; ordinary combinations of
    // prefixes and ignores cause no warning.
    for args in [
        &["--select", "MG401"][..],
        &["--select", "MG4"],
        &["--select", "MG1,MG4", "--ignore", "MG113,MG2"],
    ] {
        check(args)
            .code(1)
            .stdout(predicate::str::contains("[MG401]"))
            .stderr("");
    }
    // An active rule that is not applicable to any document is no error.
    check(&["--select", "yadr-syntax"]).code(0).stderr("");
}

#[test]
fn cancelled_select_entries_cause_a_warning() {
    let dir = project_with_lint("ignore = [\"MG402\"]");
    let check = |args: &[&str]| {
        madrguard(dir.path())
            .args(["check", "adr", "--select", "MG4,MG402"])
            .args(args)
            .assert()
            .code(1)
            .stdout(predicate::str::contains("[MG401]"))
    };
    check(&[]).stderr(
        predicate::str::starts_with(
            "warning: `--select MG402` has no effect: cancelled by `lint.ignore` (MG402) in `",
        )
        .and(predicate::str::contains("\n").count(1)),
    );
    check(&["--quiet"]).stderr("");
}

#[test]
fn quiet_mode_prints_only_findings() {
    let dir = project(&[("adr/0001-x.md", VALID)]);
    madrguard(dir.path())
        .args(["check", "adr", "--quiet"])
        .assert()
        .code(0)
        .stdout("")
        .stderr("");
}

#[test]
fn invalid_utf8_is_an_operational_failure() {
    let dir = project(&[]);
    fs::create_dir_all(dir.path().join("adr")).expect("mkdir");
    fs::write(dir.path().join("adr/0001-x.md"), [0xff, 0xfe, 0x00]).expect("write");
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(2)
        .stdout(
            "adr/0001-x.md: failure: file is not valid UTF-8\n\n\
             No documents checked.\n\
             1 input could not be analyzed.\n",
        );
}

#[test]
fn summary_does_not_claim_success_for_incomplete_runs() {
    let with_finding = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[
        ("clean/0001-x.md", VALID),
        ("mixed/0001-x.md", VALID),
        ("findings/0001-x.md", &with_finding),
    ]);
    fs::create_dir(dir.path().join("empty")).expect("mkdir");
    for path in [
        "mixed/0002-y.md",
        "findings/0002-y.md",
        "findings/0003-z.md",
    ] {
        fs::write(dir.path().join(path), [0xff]).expect("write");
    }
    let check = |args: &[&str], code| {
        let assert = madrguard(dir.path())
            .arg("check")
            .args(args)
            .write_stdin(VALID)
            .assert()
            .code(code);
        String::from_utf8(assert.get_output().stdout.clone()).expect("utf-8")
    };

    // Nothing failed and nothing was skipped.
    assert_eq!(
        check(&["clean"], 0),
        "All checks passed (1 document checked).\n"
    );

    // One input failed, the other one has no findings.
    let failure = "mixed/0002-y.md: failure: file is not valid UTF-8\n\n";
    assert_eq!(
        check(&["mixed"], 2),
        format!(
            "{failure}No problems found (1 document checked).\n\
             1 input could not be analyzed.\n"
        )
    );

    // Findings and failures: both numbers.
    let findings = check(&["findings"], 2);
    let summary = "\n\nFound 1 problem (0 errors, 1 warning, 0 info) in 1 document checked.\n\
                   1 fixable with --fix.\n\
                   2 inputs could not be analyzed.\n";
    assert!(findings.ends_with(summary), "{findings}");

    // Only skipped checks, for a single file and for standard input.
    let inputs: [&[&str]; 2] = [
        &["clean/0001-x.md"],
        &["-", "--stdin-filename", "clean/0001-x.md"],
    ];
    for input in inputs {
        assert_eq!(
            check(input, 0),
            "No problems found (1 document checked).\n\
             3 checks could not be performed (use --verbose to list them).\n"
        );
        let verbose = check(&[input, &["--verbose"]].concat(), 0);
        assert!(
            verbose.ends_with(" is unknown\n\nNo problems found (1 document checked).\n"),
            "{verbose}"
        );
    }

    // No file at all.
    assert_eq!(
        check(&["empty", "--allow-empty"], 0),
        "No documents checked.\n"
    );

    // `--quiet` drops the summary, but not the failures.
    assert_eq!(check(&["empty", "--allow-empty", "--quiet"], 0), "");
    assert_eq!(check(&["mixed", "--quiet"], 2), failure);

    // An output file contains the same text, including the failures.
    assert_eq!(check(&["findings", "--output", "report.txt"], 2), "");
    let written = fs::read_to_string(dir.path().join("report.txt")).expect("report");
    assert_eq!(written, findings);

    // After fixes, the result line follows the same rules.
    let fixed = check(&["findings", "--fix"], 2);
    let summary = "\n\nFixed 1 problem.\n\
                   No problems found (1 document checked).\n\
                   2 inputs could not be analyzed.\n";
    assert!(fixed.ends_with(summary), "{fixed}");
}

/// Every row of the table in `docs/configuration.md`, section "Result of a
/// run", for every output format.
#[test]
fn exit_codes_distinguish_skipped_from_passed_checks() {
    const PASSED: &str = "All checks passed (1 document checked).\n";
    const NONE: &str = "No applicable check could be performed (1 document).\n";
    const NONE_SKIPPED: &str = "1 check could not be performed (use --verbose to list them).\n";
    const LISTING: &str = "the complete listing of directory `adr` is unknown";
    let list_marker = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let external = format!("{VALID}\nSee <http://127.0.0.1:9/x>.\n");
    let local = format!("{VALID}\nSee [y](0002-y.md).\n");
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        ("marker/0001-x.md", &list_marker),
        ("external/0001-x.md", &external),
        ("external/0002-y.md", VALID),
        ("local/0001-x.md", &local),
        ("broken/0001-x.yaml", "title: [x\n"),
        ("broken/0002-y.md", VALID),
        ("mixed/0001-x.md", VALID),
        ("title/0001-x.md", "# T\n"),
        ("open/0001-x.md", "---\nstatus: accepted\n\n# T\n"),
        ("linked/0001-x.md", &list_marker),
        ("own/madrguard.toml", ""),
        ("own/0001-x.md", VALID),
        ("network.toml", "[links]\nnetwork = true\n"),
        ("no-network.toml", "[links]\nnetwork = false\n"),
        (
            "yadr.toml",
            "[files]\nformats = [\"madr\", \"yadr\"]\ninclude = [\"**/*.md\", \"**/*.yaml\"]\n",
        ),
    ]);
    fs::create_dir(dir.path().join("empty")).expect("mkdir");
    fs::write(dir.path().join("mixed/0002-y.md"), [0xff]).expect("write");
    // Refused by --fix.
    let link = dir.path().join("link");
    fs::hard_link(dir.path().join("linked/0001-x.md"), link).expect("hard link");

    // Arguments, exit code, end of the human output, part of stderr.
    let skipped = format!("no applicable check could be performed: MG503 skipped ({LISTING})");
    let off = "no applicable check could be performed: MG305 skipped (link checks are off; \
               enable them with --check-links or `links.network = true`)";
    let turned_off = "no applicable check could be performed: MG305 skipped (link checks are \
                      turned off by --no-check-links; pass --check-links instead to enable them)\n";
    let unnamed = "no applicable check could be performed: MG501 skipped \
                   (the path of the document is unknown)";
    let unreadable = "no applicable check could be performed: MG305 skipped \
                      (the document could not be read; see the format's syntax rule)\n";
    let no_rule = "no rule is active";
    let no_file = "no ADR files found to check";
    let no_report = "already exists; pass --force to overwrite it";
    let rows: &[(&str, i32, &str, &str)] = &[
        // Invalid invocation or configuration.
        ("adr --select MG999", 2, "", "unknown rule selector"),
        // Paths of different projects.
        ("adr own", 2, "", "the paths belong to different projects"),
        (
            "own adr --allow-empty",
            2,
            "",
            "the paths belong to different projects",
        ),
        // No active rule; also with --allow-empty.
        ("adr --select MG401 --ignore MG401", 2, "", no_rule),
        (
            "empty --select MG401 --ignore MG401 --allow-empty",
            2,
            "",
            no_rule,
        ),
        // The report could not be written; also with --allow-empty.
        ("adr --output yadr.toml", 2, "", no_report),
        ("empty --allow-empty --output yadr.toml", 2, "", no_report),
        // No input.
        ("empty", 2, "", no_file),
        (
            "empty --allow-empty",
            0,
            "No documents checked.\n",
            "warning: no ADR",
        ),
        (
            "empty --allow-empty --select MG503,MG305",
            0,
            "No documents checked.\n",
            "",
        ),
        // An input could not be analyzed: with and without other results.
        ("mixed", 2, "1 input could not be analyzed.\n", ""),
        (
            "mixed/0001-x.md mixed/0002-y.md --select MG503",
            2,
            "analyzed.\n",
            &skipped.replace("adr", "mixed"),
        ),
        // A fix could not be written: with and without findings that count.
        (
            "linked --fix",
            2,
            "1 fixable with --fix.\n",
            "error: 1 file could not be fixed; no fixes were applied:\n",
        ),
        (
            "linked marker --fix --fail-on error",
            2,
            "1 fixable with --fix.\n",
            "error: 1 file could not be fixed; 1 fix was already applied:\n",
        ),
        // Findings, with and without skipped checks.
        ("marker", 1, "1 fixable with --fix.\n", ""),
        (
            "marker/0001-x.md --select MG401,MG503",
            1,
            "(use --verbose to list them).\n",
            "",
        ),
        (
            "marker/0001-x.md --select MG401,MG503 --fail-on error",
            0,
            "(use --verbose to list them).\n",
            "",
        ),
        // Every applicable check skipped.
        (
            "adr/0001-x.md --select MG503",
            2,
            "(use --verbose to list them).\n",
            &skipped,
        ),
        ("adr/0001-x.md --select MG503 --verbose", 2, NONE, &skipped),
        ("adr/0001-x.md --select MG503 --quiet", 2, "", &skipped),
        (
            "adr/0001-x.md --select MG503 --fail-on error --allow-empty",
            2,
            "",
            &skipped,
        ),
        ("adr/0001-x.md --select MG503 --fix", 2, "", &skipped),
        (
            "- --stdin-filename adr/0001-x.md --select MG503",
            2,
            "",
            &skipped,
        ),
        ("adr/0001-x.md --select MG503,yadr-syntax", 2, "", &skipped),
        // MG304 has no path to judge: no link, or only an external one.
        ("adr/0001-x.md --select MG503,MG304", 2, "", &skipped),
        ("external/0001-x.md --select MG305,MG304", 2, NONE, off),
        // The other rules find nothing to judge.
        (
            "title/0001-x.md --select MG201,MG503",
            2,
            NONE_SKIPPED,
            &skipped.replace("adr", "title"),
        ),
        (
            "title/0001-x.md --select MG105,MG401,MG601,MG503",
            2,
            NONE_SKIPPED,
            &skipped.replace("adr", "title"),
        ),
        // The front matter has no end, so its content is unknown.
        (
            "open --select MG202",
            2,
            NONE_SKIPPED,
            "MG202 skipped (the metadata could not be read)",
        ),
        // Standard input without a name: also what needs only the name.
        ("- --select MG501", 2, NONE_SKIPPED, unnamed),
        ("- --select MG501 --verbose", 2, NONE, unnamed),
        (
            "broken/0001-x.yaml --config yadr.toml --select MG101",
            2,
            "",
            "MG101 skipped (the document could not be read",
        ),
        // The rules for its format cannot judge it either.
        (
            "broken/0001-x.yaml --config yadr.toml --select MG115",
            2,
            NONE_SKIPPED,
            "MG115 skipped (the document could not be read",
        ),
        (
            "broken/0001-x.yaml --config yadr.toml --select MG116",
            2,
            NONE_SKIPPED,
            "MG116 skipped (the document could not be read",
        ),
        (
            "broken/0001-x.yaml --config yadr.toml --select MG117",
            2,
            NONE_SKIPPED,
            "MG117 skipped (the document could not be read",
        ),
        (
            "broken --config yadr.toml --select MG602",
            2,
            NONE_SKIPPED,
            "MG602 skipped (the document could not be read",
        ),
        // Its links are unknown, also while link checks are off.
        (
            "broken/0001-x.yaml --config yadr.toml --select MG301",
            2,
            NONE_SKIPPED,
            "MG301 skipped (the document could not be read",
        ),
        (
            "broken/0001-x.yaml --config yadr.toml --select MG305",
            2,
            NONE_SKIPPED,
            unreadable,
        ),
        (
            "broken/0001-x.yaml --config yadr.toml --select MG305 --check-links",
            2,
            NONE_SKIPPED,
            unreadable,
        ),
        (
            "broken/0001-x.yaml external/0001-x.md --config yadr.toml --select MG305",
            2,
            "(use --verbose to list them).\n",
            "see the format's syntax rule); MG305 skipped (link checks are off; ",
        ),
        (
            "external/0001-x.md --select MG305 --check-links",
            2,
            "",
            "private or loopback address",
        ),
        // The same for link checks that are off.
        ("external/0001-x.md --select MG305", 2, NONE, off),
        (
            "external/0001-x.md --config network.toml --select MG305 --no-check-links",
            2,
            NONE,
            turned_off,
        ),
        (
            "external/0001-x.md --config no-network.toml --select MG305 --no-check-links",
            2,
            NONE,
            turned_off,
        ),
        // `links.network` is not set.
        (
            "external/0001-x.md --select MG305 --no-check-links",
            2,
            NONE,
            turned_off,
        ),
        (
            "external/0001-x.md --select MG305 --check-links --no-check-links",
            2,
            NONE,
            turned_off,
        ),
        (
            "external/0001-x.md --select MG305 --no-check-links --check-links",
            2,
            "",
            "private or loopback address",
        ),
        (
            "external/0001-x.md --select MG305,MG503 --no-check-links",
            2,
            "",
            "; MG305 skipped (link checks are turned off by --no-check-links; ",
        ),
        (
            "external --select MG305",
            2,
            "No applicable check could be performed (2 documents).\n",
            off,
        ),
        (
            "external/0001-x.md --select MG305,MG503",
            2,
            "",
            "; MG305 skipped (link checks are off; ",
        ),
        // Some checks skipped, for another rule or another document.
        (
            "-",
            0,
            "5 checks could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "adr/0001-x.md",
            0,
            "3 checks could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "adr/0001-x.md --select MG101,MG503",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "broken --config yadr.toml --select MG101",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "adr external/0001-x.md --select MG503",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "marker/0001-x.md --select MG401,MG503 --fix",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        (
            "local/0001-x.md --select MG304,MG503",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        // A rule about the whole document always judges it.
        (
            "title/0001-x.md --select MG109,MG503",
            0,
            "1 check could not be performed (use --verbose to list them).\n",
            "",
        ),
        // No applicable check.
        ("title/0001-x.md --select MG201", 0, PASSED, ""),
        ("adr/0001-x.md --select MG304", 0, PASSED, ""),
        ("adr --select yadr-syntax", 0, PASSED, ""),
        ("adr --select MG305", 0, PASSED, ""),
        ("adr --select MG305 --check-links", 0, PASSED, ""),
        // Performed without findings; link checks that are off stay silent.
        ("adr", 0, PASSED, ""),
        (
            "external",
            0,
            "All checks passed (2 documents checked).\n",
            "",
        ),
        ("external/0001-x.md --select MG101,MG305", 0, PASSED, ""),
    ];
    let marker = dir.path().join("marker/0001-x.md");
    for &(arguments, code, end, error) in rows {
        for format in ["human", "json", "github", "errorformat", "sarif", "gitlab"] {
            let assert = madrguard(dir.path())
                .arg("check")
                .args(arguments.split(' '))
                .args(["--format", format])
                .write_stdin(VALID)
                .assert();
            fs::write(&marker, &list_marker).expect("undo --fix");
            let output = assert.get_output();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let run = format!("{arguments} ({format})\n{stdout}\n{stderr}");
            assert_eq!(output.status.code(), Some(code), "{run}");
            assert!(stderr.contains(error), "{run}");
            // An error message always belongs to exit code 2.
            assert!(code == 2 || !stderr.contains("error:"), "{run}");
            if format == "human" {
                assert!(stdout.ends_with(end), "{run}");
                assert!(code == 0 || !stdout.contains("All checks passed"), "{run}");
            }
        }
    }
}

#[test]
fn completely_skipped_runs_still_write_the_report() {
    let dir = project(&[("adr/0001-x.md", VALID)]);
    madrguard(dir.path())
        .args(["check", "adr/0001-x.md", "--select", "MG503,MG504"])
        .args(["--format", "json", "--output", "report.json"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(
            "error: no applicable check could be performed: MG503, MG504 skipped \
             (the complete listing of directory `adr` is unknown)\n",
        );
    let report = fs::read_to_string(dir.path().join("report.json")).expect("report");
    let report: serde_json::Value = serde_json::from_str(&report).expect("json");
    assert_eq!(report["summary"]["skipped"], 2);
}

#[test]
fn crlf_and_unicode_documents() {
    let text = VALID.replace('\n', "\r\n").replace(
        "PostgreSQL for Persistence",
        "Persistenz mit PostgreSQL – Überblick",
    );
    let dir = project(&[(
        "adr/0001-x.md",
        &format!("{text}\r\n[link](#use-persistenz-mit-postgresql--überblick)\r\n"),
    )]);
    madrguard(dir.path())
        .args(["check", "adr"])
        .assert()
        .code(0);
}

/// Frames messages as the Language Server Protocol does.
fn lsp_input(messages: &[serde_json::Value]) -> Vec<u8> {
    messages
        .iter()
        .map(ToString::to_string)
        .flat_map(|m| format!("Content-Length: {}\r\n\r\n{m}", m.len()).into_bytes())
        .collect()
}

#[test]
fn language_server_runs_over_stdio() {
    let dir = project(&[]);
    let message = |method: &str| serde_json::json!({ "jsonrpc": "2.0", "method": method });
    let mut initialize = message("initialize");
    initialize["id"] = 1.into();
    initialize["params"] = serde_json::json!({ "capabilities": {} });
    let mut initialized = message("initialized");
    initialized["params"] = serde_json::json!({});
    let mut shutdown = message("shutdown");
    shutdown["id"] = 2.into();
    let exit = message("exit");

    // stdout must contain nothing but messages.
    let session = lsp_input(&[
        initialize.clone(),
        initialized.clone(),
        shutdown,
        exit.clone(),
    ]);
    madrguard(dir.path())
        .args(["lsp", "--stdio"])
        .write_stdin(session)
        .assert()
        .code(0)
        .stdout(
            predicate::str::starts_with("Content-Length: ")
                .and(predicate::str::contains("\"name\":\"madrguard\""))
                .and(predicate::str::contains("\"id\":2")),
        )
        .stderr("");

    // Ending without `shutdown` is an error by the protocol.
    madrguard(dir.path())
        .arg("lsp")
        .write_stdin(lsp_input(&[initialize, initialized, exit]))
        .assert()
        .code(1);
}

#[test]
fn web_service_is_not_part_of_the_cli() {
    let dir = project(&[]);
    madrguard(dir.path())
        .arg("--help")
        .assert()
        .code(0)
        .stdout(predicate::str::contains("\n  serve ").not());
    madrguard(dir.path())
        .arg("serve")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unrecognized subcommand"));
}

/// Exit code, stdout and stderr of `check` with `args`.
fn check(dir: &Path, args: &[&str], stdin: &str) -> (Option<i32>, String, String) {
    let mut command = madrguard(dir);
    let output = command.arg("check").args(args).write_stdin(stdin).output();
    let output = output.expect("run");
    (
        output.status.code(),
        String::from_utf8(output.stdout).expect("UTF-8"),
        String::from_utf8(output.stderr).expect("UTF-8"),
    )
}

/// Parses a report and returns the number of findings and of inputs that could
/// not be analyzed. Fails if stdout contains anything else.
fn parse_report(format: &str, stdout: &str) -> (usize, usize) {
    let json = || serde_json::from_str::<serde_json::Value>(stdout).expect("JSON");
    let count = |value: &serde_json::Value| value.as_array().expect("array").len();
    match format {
        "json" => (count(&json()["diagnostics"]), count(&json()["failures"])),
        "sarif" => {
            assert_valid_sarif(&json());
            let run = &json()["runs"][0];
            let notifications = &run["invocations"][0]["toolExecutionNotifications"];
            let notifications = notifications.as_array().expect("array");
            let errors = notifications.iter().filter(|n| n["level"] == "error");
            (count(&run["results"]), errors.count())
        }
        // Has no place for failures.
        "gitlab" => (gitlab_issues(stdout.as_bytes()).len(), 0),
        "github-actions" | "errorformat" => {
            let is_finding = |line: &str| {
                if format == "errorformat" {
                    let [_, row, column, severity, message] =
                        line.splitn(5, ':').collect::<Vec<_>>()[..]
                    else {
                        panic!("not a finding: {line}");
                    };
                    assert!(row.parse::<u32>().is_ok() && column.parse::<u32>().is_ok());
                    assert!([" error", " warning", " info"].contains(&severity));
                    message.starts_with(" [MG")
                } else {
                    let command = line.strip_prefix("::").and_then(|l| l.split_once("::"));
                    let (command, _) = command.expect("a workflow command");
                    let (level, properties) = command.split_once(' ').expect("properties");
                    assert!(["error", "warning", "notice"].contains(&level));
                    properties.contains(",title=MG")
                }
            };
            let findings = stdout.lines().filter(|line| is_finding(line)).count();
            (findings, stdout.lines().count() - findings)
        }
        // For people: the findings come first, and progress is not among them.
        "human" => {
            assert!(stdout.starts_with("adr/0001-x.md:"), "{stdout}");
            assert!(!stdout.contains("Checking"), "{stdout}");
            let count = |part| stdout.matches(part).count();
            (count("[MG401]"), count(": failure: "))
        }
        other => panic!("no parser for {other}"),
    }
}

/// stdout contains only the report, also if an input cannot be analyzed.
#[test]
fn every_format_separates_the_report_from_messages() {
    // The address is refused without a request.
    let text = VALID.replace("* PostgreSQL", "- PostgreSQL") + "\nSee <http://127.0.0.1:9/x>.\n";
    let dir = project(&[("adr/0001-x.md", &text)]);
    fs::write(dir.path().join("adr/0002-y.md"), [0xff]).expect("write");
    for format in CheckFormat::value_variants() {
        let format = format.to_possible_value().expect("a value");
        let format = format.get_name();
        let (failures, error) = if format == "gitlab" {
            (0, "error: adr/0002-y.md: file is not valid UTF-8\n")
        } else {
            (1, "")
        };
        for (quiet, progress) in [
            (&[][..], "Checking 1 external link...\n"),
            (&["--quiet"], ""),
        ] {
            let args = [&["adr", "--check-links", "-f", format], quiet].concat();
            let (code, stdout, stderr) = check(dir.path(), &args, "");
            assert_eq!(code, Some(2), "{args:?}");
            assert_eq!(stderr, format!("{progress}{error}"), "{args:?}");
            assert_eq!(parse_report(format, &stdout), (1, failures), "{stdout}");
        }
    }
}

#[test]
fn a_dash_as_output_is_the_same_as_no_output() {
    const FIXABLE: &str = "# A   \n\n# B\n";
    let dir = project(&[("adr/0001-x.md", FIXABLE), ("ok/0001-x.md", VALID)]);
    fs::create_dir(dir.path().join("broken")).expect("directory");
    fs::write(dir.path().join("broken/0001-x.md"), b"# \xff").expect("write");
    // A file with this name is neither read nor written, whether it exists or not.
    for existing in [None, Some("precious")] {
        if let Some(text) = existing {
            fs::write(dir.path().join("-"), text).expect("write");
        }
        let before = entries(dir.path());
        for format in [
            "human",
            "json",
            "github-actions",
            "errorformat",
            "sarif",
            "gitlab",
        ] {
            for line in [
                "adr",
                "adr --quiet",
                "adr --verbose",
                "adr --fix",
                "adr --fail-on error --select MG402",
                "ok",
                "broken",
                "ok/0001-x.md --select MG503",
                "- --verbose",
                "- --stdin-filename adr/0002-y.md",
            ] {
                let mut args: Vec<&str> = line.split(' ').collect();
                args.extend(["--format", format]);
                let run = |output: &[&str]| {
                    let document = dir.path().join("adr/0001-x.md");
                    fs::write(&document, FIXABLE).expect("write");
                    let result = check(dir.path(), &[&args, output].concat(), FIXABLE);
                    (result, fs::read_to_string(document).expect("read"))
                };
                let expected = run(&[]);
                for output in [
                    &["-o", "-"][..],
                    &["-o-"],
                    &["--output", "-"],
                    &["--output=-"],
                ] {
                    assert_eq!(run(output), expected, "{args:?} {output:?}");
                }
            }
        }
        assert_eq!(entries(dir.path()), before);
        let found = fs::read_to_string(dir.path().join("-")).ok();
        assert_eq!(found.as_deref(), existing);
    }
}

#[test]
fn force_is_rejected_for_stdout_before_any_side_effect() {
    let dir = project_with_side_effects();
    let document = dir.path().join("adr/0001-x.md");
    let before = fs::read(&document).expect("read");
    fs::write(dir.path().join("-"), "precious").expect("write");
    let args = ["adr", "--fix", "--check-links", "--force", "-o", "-"];
    let (code, stdout, stderr) = check(dir.path(), &args, "");
    assert_eq!((code, stdout.as_str()), (Some(2), ""));
    assert_eq!(
        stderr,
        "error: --force cannot be used with `--output -`, which means stdout; \
         for a file named `-`, pass `--output ./-`\n"
    );
    assert_eq!(fs::read(&document).expect("read"), before);
    let file = fs::read_to_string(dir.path().join("-")).expect("read");
    assert_eq!(file, "precious");
}

#[test]
fn a_file_named_dash_needs_a_directory() {
    let dir = project(&[("adr/0001-x.md", VALID)]);
    let file = dir.path().join("-");
    let (_, report, _) = check(dir.path(), &["adr"], "");
    let run = |args: &[&str]| check(dir.path(), args, "");

    let written = (Some(0), String::new(), String::new());
    assert_eq!(run(&["adr", "-o", "./-"]), written);
    assert_eq!(fs::read_to_string(&file).expect("read"), report);

    // The usual rules for files apply.
    fs::write(&file, "old").expect("write");
    let (code, _, stderr) = run(&["adr", "-o", "./-"]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("already exists"), "{stderr}");
    assert_eq!(fs::read_to_string(&file).expect("read"), "old");
    assert_eq!(run(&["adr", "--force", "-o", "./-"]), written);
    assert_eq!(fs::read_to_string(&file).expect("read"), report);

    fs::write(&file, "").expect("write");
    for (args, role) in [
        (&["./-"][..], "one of the checked documents"),
        (&["adr", "--config", "./-"], "the active configuration file"),
    ] {
        let (code, _, stderr) = run(&[args, &["--force", "-o", "./-"]].concat());
        assert_eq!(code, Some(2), "{args:?}");
        assert!(stderr.contains(role), "{args:?}: {stderr}");
        assert_eq!(fs::read_to_string(&file).expect("read"), "");
    }
}

/// What `--verbose` shows on stderr. `root` has to be spelled like the paths that
/// madrguard derives from the current directory.
fn context(root: &Path, config: Option<&str>, rules: usize, links: &str) -> String {
    let config = config.map_or_else(
        || "built-in defaults".to_owned(),
        |file| format!("`{}`", root.join(file).display()),
    );
    format!(
        "Project root: `{}`\nConfiguration: {config}\nActive rules: {rules}\n\
         External links: {links}\n",
        root.display()
    )
}

/// The path of `dir` as the current directory of a process: on macOS, the
/// temporary directory is reached through a symbolic link.
fn as_current_dir(dir: &TempDir) -> std::path::PathBuf {
    if cfg!(windows) {
        dir.path().to_path_buf()
    } else {
        dir.path().canonicalize().expect("resolve")
    }
}

#[test]
fn verbose_shows_the_context_on_stderr_only() {
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        ("own/madrguard.toml", "[lint]\nselect = [\"MG1\"]\n"),
        ("own/0001-x.md", VALID),
        ("network.toml", "[links]\nnetwork = true\n"),
    ]);
    let base = as_current_dir(&dir);
    let own = base.join("own");
    let listed = madrguard(&base)
        .args(["rules", "--format", "json"])
        .output()
        .expect("run");
    let rules: Vec<serde_json::Value> = serde_json::from_slice(&listed.stdout).expect("JSON");
    let all = rules.len();
    let mg1 = rules
        .iter()
        .filter(|rule| rule["id"].as_str().expect("ID").starts_with("MG1"))
        .count();
    let off = "not checked";
    let inactive = "not checked (enabled, but the rule that checks them is not active)";
    for (line, expected) in [
        ("adr", context(&base, None, all, off)),
        ("own", context(&own, Some("madrguard.toml"), mg1, off)),
        ("adr --root adr", context(&base.join("adr"), None, all, off)),
        (
            "adr --config network.toml",
            context(&base, Some("network.toml"), all, "checked"),
        ),
        (
            "adr --config network.toml --no-check-links",
            context(&base, Some("network.toml"), all, off),
        ),
        (
            "adr --select MG1 --ignore MG102",
            context(&base, None, mg1 - 1, off),
        ),
        (
            "adr --select MG101 --check-links",
            context(&base, None, 1, inactive),
        ),
        ("adr --fix", context(&base, None, all, off)),
        ("-", context(&base, None, all, off)),
        (
            "- --stdin-filename own/0002-y.md",
            context(&own, Some("madrguard.toml"), mg1, off),
        ),
    ] {
        for format in [
            "human",
            "json",
            "github-actions",
            "errorformat",
            "sarif",
            "gitlab",
        ] {
            let mut args: Vec<&str> = line.split(' ').collect();
            args.extend(["--format", format]);
            let silent = check(&base, &args, VALID);
            assert_eq!((silent.0, silent.2.as_str()), (Some(0), ""), "{args:?}");
            args.push("-v");
            let verbose = check(&base, &args, VALID);
            assert_eq!((verbose.0, &verbose.2), (Some(0), &expected), "{args:?}");
            // The human format also lists skipped checks.
            if format != "human" {
                assert_eq!(verbose.1, silent.1, "{args:?}");
            }
        }
    }
}

#[test]
fn verbose_shows_the_context_before_a_later_error() {
    let dir = project(&[("adr/0001-x.md", VALID), ("old.txt", "old")]);
    let base = as_current_dir(&dir);
    fs::create_dir(base.join("empty")).expect("mkdir");
    for line in ["empty", "missing", "adr --output old.txt"] {
        let mut args: Vec<&str> = line.split(' ').collect();
        let (code, _, error) = check(&base, &args, "");
        assert_eq!(code, Some(2), "{line}");
        args.push("--verbose");
        let (code, stdout, stderr) = check(&base, &args, "");
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{line}");
        assert!(stderr.starts_with("Project root: `"), "{line}: {stderr}");
        assert!(stderr.ends_with(&format!("\n{error}")), "{line}: {stderr}");
        assert_eq!(stderr.lines().count(), 5, "{line}: {stderr}");
    }
}

#[test]
fn quiet_with_verbose_is_rejected_before_any_side_effect() {
    let dir = project_with_side_effects();
    let before = entries(dir.path());
    let document = dir.path().join("adr/0001-x.md");
    let text = fs::read(&document).expect("read");
    for options in [["-q", "-v"], ["--verbose", "--quiet"]] {
        let args = [&["adr", "--fix", "-o", "report.txt"], &options[..]].concat();
        let (code, stdout, stderr) = check(dir.path(), &args, "");
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{options:?}");
        assert!(stderr.contains("cannot be used with"), "{stderr}");
        assert!(!stderr.contains("Project root"), "{stderr}");
        assert_eq!(entries(dir.path()), before);
        assert_eq!(fs::read(&document).expect("read"), text);
    }
}

#[test]
fn wrong_uses_of_stdin_point_to_the_help() {
    let dir = project(&[("p/0001-x.md", VALID)]);
    for (line, expected) in [
        ("- p", "`-` (stdin) cannot be combined with other paths"),
        ("- --fix", "--fix cannot be used with stdin"),
        (
            "p --stdin-filename p/0002-y.md",
            "--stdin-filename requires `-` as path",
        ),
        (
            "- --stdin-filename ../x.md",
            "--stdin-filename lies outside the project root",
        ),
        (
            "- --root p --stdin-filename ../x.md",
            "use --root to choose another root",
        ),
    ] {
        let args: Vec<&str> = line.split(' ').collect();
        let (code, stdout, stderr) = check(dir.path(), &args, VALID);
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{line}");
        let end = format!("{expected}\n\nFor more information, try 'madrguard check --help'.\n");
        assert!(stderr.starts_with("error: "), "{line}: {stderr}");
        assert!(stderr.ends_with(&end), "{line}: {stderr}");
    }
}

/// Showing the context must not cost the report or the fixes.
#[test]
fn verbose_works_if_nobody_reads_stderr() {
    let text = VALID.replace("\n* MongoDB", "\n- MongoDB");
    let dir = project(&[("adr/0001-x.md", &text)]);
    let run = |args: &[&str]| {
        let (reader, writer) = std::io::pipe().expect("pipe");
        drop(reader);
        let output = std::process::Command::new(assert_cmd::cargo::cargo_bin!("madrguard"))
            .current_dir(dir.path())
            .args(["check", "adr", "--format", "json"])
            .args(args)
            .stderr(writer)
            .output()
            .expect("run");
        let report = String::from_utf8(output.stdout).expect("UTF-8");
        (output.status.code(), report)
    };
    let silent = run(&[]);
    assert!(silent.1.contains("MG401"), "{}", silent.1);
    assert_eq!(run(&["-v"]), silent);

    let (code, report) = run(&["-v", "--fix"]);
    assert_eq!(code, Some(0), "{report}");
    let fixed = fs::read_to_string(dir.path().join("adr/0001-x.md")).expect("read");
    assert_eq!(fixed, VALID);
}

/// A name must neither start a line, which GitHub Actions could take for a
/// command, nor reach the terminal as an escape sequence. Windows permits no
/// such names.
#[cfg(unix)]
#[test]
fn control_characters_in_names_are_escaped() {
    const NAME: &str = "a\n::error::b\r\u{1b}[31m";
    const SHOWN: &str = r"a\n::error::b\r\u{1b}[31m";

    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[
        (&format!("{NAME}/adr/0001-x.md"), "# A\n\n# B\n"),
        (&format!("{NAME}/broken/0001-x.md"), &fixable),
        (&format!("{NAME}/none/notes.txt"), ""),
        (&format!("{NAME}/wrong.toml"), "[lint]\nx = 1\n"),
        ("names/0001-x.md", VALID),
        (&format!("names/0001-{NAME}.md"), VALID),
    ]);
    fs::write(dir.path().join(NAME).join("broken/0002-y.md"), [0xff]).expect("write");
    let check = |args: &[&str], code: i32| {
        let args: Vec<String> = args.iter().map(|arg| arg.replace("NAME", NAME)).collect();
        let output = madrguard(dir.path()).arg("check").args(&args).output();
        let output = output.expect("run");
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        let text = |bytes| String::from_utf8(bytes).expect("UTF-8");
        (text(output.stdout), text(output.stderr))
    };
    let assert_escaped = |text: &str| {
        assert!(text.contains(SHOWN), "{text}");
        assert!(!text.contains(['\r', '\u{1b}']), "{text}");
        assert!(!text.lines().any(|l| l.starts_with("::")), "{text}");
    };

    // Errors.
    for args in [
        &["NAME/none", "--root", "NAME"][..],
        &["NAME/missing"],
        &["NAME/adr", "--root", "names"],
        &["names", "--root", "NAME/missing"],
        &["names", "--config", "NAME/missing.toml"],
        &["names", "--config", "NAME/wrong.toml"],
        &["names", "--output", "NAME"],
        &["names", "--output", "NAME/missing/report"],
    ] {
        let (stdout, stderr) = check(args, 2);
        assert_eq!(stdout, "", "{args:?}");
        assert_escaped(&stderr);
        // Only the error of the TOML parser has more lines.
        let lines = if args.contains(&"NAME/wrong.toml") {
            5
        } else {
            1
        };
        assert_eq!(stderr.lines().count(), lines, "{args:?}: {stderr}");
    }

    // Reports: the path of a finding, and names in messages.
    for (format, separator) in [("human", ""), ("errorformat", ": ")] {
        let finding = ["NAME/adr", "--select", "MG109", "--format", format];
        let (stdout, _) = check(&finding, 1);
        assert_escaped(&stdout);
        let expected = format!("{SHOWN}/adr/0001-x.md:3:1: error{separator}[MG109] `B` is");
        assert!(stdout.starts_with(&expected), "{stdout}");
        let (stdout, _) = check(&["names", "--select", "MG5", "--format", format], 1);
        assert!(stdout.contains("0001 is already used by"), "{stdout}");
        assert_escaped(&stdout);
    }
    // Formats with an escaping of their own keep the name.
    let (stdout, _) = check(&["NAME/adr", "--select", "MG109", "-f", "json"], 1);
    let report: serde_json::Value = serde_json::from_str(&stdout).expect("JSON");
    let path = &report["diagnostics"][0]["location"]["path"];
    assert_eq!(*path, format!("{NAME}/adr/0001-x.md"));
    let (stdout, _) = check(&["NAME/adr", "--select", "MG109", "-f", "github"], 1);
    let expected = "::error file=a%0A%3A%3Aerror%3A%3Ab%0D\u{1b}[31m/adr/0001-x.md,line=3,";
    assert!(stdout.starts_with(expected), "{stdout}");

    // Files are found and written under their real names.
    let args = ["NAME/broken", "--select", "MG401", "-f", "gitlab", "--fix"];
    let (_, stderr) = check(&[&args[..], &["-o", "NAME/report"]].concat(), 2);
    assert_escaped(&stderr);
    assert!(stderr.contains("\n  fixed: `"), "{stderr}");
    assert!(stderr.contains("\n  not analyzed: `"), "{stderr}");
    let read = |file: &str| fs::read_to_string(dir.path().join(NAME).join(file)).expect("read");
    assert_eq!(read("broken/0001-x.md").matches("\n* ").count(), 2);
    assert_eq!(read("report"), "[]\n");
}

/// The same for the text of documents. Tabs stay, and so does the position of the
/// marker below the excerpt.
#[test]
fn control_characters_in_documents_are_escaped() {
    let text = "# A\n\n# B\u{1b}[31m\r::error::c\n\n\t\u{1b}x\t[l](gone%0A::error::d)\n";
    let dir = project(&[("adr/0001-x.md", &text.replace("\n\n\t", "\n\nx\t"))]);
    let check = |format: &str| {
        let output = madrguard(dir.path())
            .args(["check", "adr", "--select", "MG109,MG301", "-f", format])
            .assert()
            .code(1)
            .get_output()
            .stdout
            .clone();
        String::from_utf8(output).expect("UTF-8")
    };
    let human = check("human");
    for expected in [
        "[MG109] `B\\u{1b}[31m` is a second",
        "\n3 | # B\\u{1b}[31m\\r::error::c\n",
        "(resolved as `adr/gone\\n::error::d`)\n",
        "\n5 | x\t\\u{1b}x\t[l](gone%0A::error::d)\n  |  \t       \t^^^^^^^^^^^^^^^^^^^^^^\n",
    ] {
        assert!(human.contains(expected), "{expected}: {human}");
    }
    let errorformat = check("errorformat");
    assert_eq!(errorformat.lines().count(), 2, "{errorformat}");
    for report in [human, errorformat] {
        assert!(!report.contains(['\r', '\u{1b}']), "{report}");
    }
}

/// The same for the configuration and for quoted arguments. The error of the TOML
/// parser keeps its lines.
#[test]
fn control_characters_in_configurations_are_escaped() {
    let dir = project(&[
        ("adr/0001-x.md", VALID),
        ("toml", "\"a\\n ::error::b\\u001b\" = 1\n"),
        ("select", "lint.select = [\"a\\n::error::b\\u001b\"]\n"),
        (
            "severity",
            "severity.\"a\\n::error::b\\u001b\" = \"error\"\n",
        ),
        ("glob", "files.include = [\"{\\n::error::b\\u001b\"]\n"),
    ]);
    const VALUE: &str = "a\n::error::b\u{1b}";
    const SHOWN: &str = r"a\n::error::b\u{1b}";
    for (args, expected, lines) in [
        (
            &["check", "adr", "--config", "toml"][..],
            r"a\n ::error::b\u{1b}",
            5,
        ),
        (&["check", "adr", "--config", "select"], SHOWN, 1),
        (&["check", "adr", "--config", "severity"], SHOWN, 1),
        (
            &["check", "adr", "--config", "glob"],
            r"{\n::error::b\u{1b}",
            1,
        ),
        (&["check", "adr", "--select", VALUE], SHOWN, 1),
        (&["check", "adr", "--ignore", VALUE], SHOWN, 1),
        (&["rules", VALUE], SHOWN, 1),
        (&["explain", VALUE], SHOWN, 1),
    ] {
        let assert = madrguard(dir.path()).args(args).assert().code(2);
        let stderr = String::from_utf8(assert.get_output().stderr.clone()).expect("UTF-8");
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert_eq!(stderr.lines().count(), lines, "{args:?}: {stderr}");
        assert!(!stderr.contains('\u{1b}'), "{args:?}: {stderr}");
    }
}

/// Windows permits no colon in names.
#[cfg(unix)]
#[test]
fn commands_in_names_are_escaped() {
    let fixable = VALID.replace("* PostgreSQL", "- PostgreSQL");
    let dir = project(&[
        ("::error::a/0001-##[error]x.md", &fixable),
        (" ::error::b/0001-x.md", &fixable),
    ]);
    fs::write(dir.path().join("::error::a/0002-y.md"), [0xff]).expect("write");
    let check = |args: &[&str]| {
        let assert = madrguard(dir.path()).arg("check").args(args).assert();
        let output = assert.code(2).get_output().clone();
        let text = |bytes| String::from_utf8(bytes).expect("UTF-8");
        (text(output.stdout), text(output.stderr))
    };
    for format in ["human", "errorformat"] {
        let args = [".", "--select", "MG303,MG401,MG5", "-v", "-f", format];
        let (stdout, stderr) = check(&args);
        for text in [&stdout, &stderr] {
            assert!(!text.contains("##["), "{text}");
            assert!(
                !text.lines().any(|l| l.trim_start().starts_with("::")),
                "{text}"
            );
        }
        for expected in [
            "\\u{3a}:error::a/0001-##\\u{5b}error]x.md:14:1: ",
            " \\u{3a}:error::b/0001-x.md:14:1: ",
            "\\u{3a}:error::a/0002-y.md:",
        ] {
            assert!(stdout.contains(expected), "{expected}: {stdout}");
        }
    }
    let (_, stderr) = check(&["##[error]c"]);
    assert!(
        stderr.contains(r"/##\u{5b}error]c` does not exist"),
        "{stderr}"
    );
}

#[test]
fn commands_in_documents_and_configurations_are_escaped() {
    let dir = project(&[
        (
            "adr/0001-x.md",
            "# A\n\nx ##[ [l](c.md##[a) ##[ [m](a::b.md) # [x] #[y] ## [z]\n",
        ),
        ("toml", "\"##[error]b\" = 1\n"),
        ("select", "lint.select = [\"##[error]b\"]\n"),
    ]);
    let run = |args: &[&str], code: i32| {
        let output = madrguard(dir.path()).args(args).assert().code(code);
        let output = output.get_output();
        String::from_utf8([&output.stdout[..], &output.stderr].concat()).expect("UTF-8")
    };
    let links = ["check", "adr", "--select", "MG301", "-f"];
    let human = run(&[&links[..], &["human"]].concat(), 1);
    let line = "3 | x ##\\u{5b} [l](c.md##\\u{5b}a) ##\\u{5b} [m](a::b.md) # [x] #[y] ## [z]\n";
    let (first, second) = (" ".repeat(11), " ".repeat(39));
    for expected in [
        format!("{line}  | {first}^^^^^^^^^^^^^^^^^^\n"),
        format!("{line}  | {second}^^^^^^^^^^^^\n"),
        "target `a::b.md`".to_owned(),
    ] {
        assert!(human.contains(&expected), "{expected}: {human}");
    }
    let errorformat = run(&[&links[..], &["errorformat"]].concat(), 1);
    for text in [
        human,
        errorformat,
        run(&["check", "adr", "--config", "toml"], 2),
        run(&["check", "adr", "--config", "select"], 2),
        run(&["rules", "##[error]b"], 2),
        run(&["explain", "##[error]b"], 2),
    ] {
        assert!(text.contains(r"##\u{5b}"), "{text}");
        assert!(!text.contains("##["), "{text}");
    }
    let json = run(&[&links[..], &["json"]].concat(), 1);
    assert!(json.contains("link target `c.md##[a`"), "{json}");
}

/// Path arguments that are not valid UTF-8.
#[cfg(unix)]
mod non_utf8_paths {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    fn os(bytes: &[u8]) -> &OsStr {
        OsStr::from_bytes(bytes)
    }

    fn check(dir: &Path, args: &[&OsStr]) -> (Option<i32>, String, String) {
        let mut command = madrguard(dir);
        let output = command.arg("check").args(args).write_stdin(VALID).output();
        let output = output.expect("run");
        (
            output.status.code(),
            String::from_utf8(output.stdout).expect("UTF-8"),
            String::from_utf8(output.stderr).expect("UTF-8"),
        )
    }

    /// Without such a file, because macOS usually refuses to create one.
    #[test]
    fn are_rejected_with_a_clear_error() {
        let dir = project(&[("adr/0001-x.md", VALID)]);
        let not_utf8 = "0002-\u{fffd}.md` cannot be used: the path below the project root `";
        let cases: [(&[&[u8]], &str); 8] = [
            (&[b"adr/0002-\xff.md"], not_utf8),
            (&[b"adr/0002-\xff.md", b"adr"], not_utf8),
            (&[b"adr/0002-\xff.md", b"--root", b"."], not_utf8),
            (&[b"-", b"--stdin-filename", b"adr/0002-\xff.md"], not_utf8),
            (
                &[
                    b"-",
                    b"--stdin-filename",
                    b"adr/0002-\xff.md",
                    b"--root",
                    b".",
                ],
                not_utf8,
            ),
            (
                &[b"adr", b"--config", b"\xff.toml"],
                "\u{fffd}.toml` does not exist",
            ),
            (
                &[b"adr", b"--root", b"\xff"],
                "\u{fffd}` is not a directory",
            ),
            // The message depends on the system: macOS can refuse the name.
            (
                &[b"adr", b"--output", b"\xff/report"],
                "error: output file `",
            ),
        ];
        let before = entries(dir.path());
        for (args, expected) in cases {
            let args: Vec<&OsStr> = args.iter().map(|arg| os(arg)).collect();
            let (code, stdout, stderr) = check(dir.path(), &args);
            assert_eq!((code, stdout.as_str()), (Some(2), ""), "{args:?}");
            assert!(stderr.starts_with("error: "), "{args:?}: {stderr}");
            assert!(stderr.contains(expected), "{args:?}: {stderr}");
            assert!(!stderr.contains("outside"), "{args:?}: {stderr}");
        }
        assert_eq!(entries(dir.path()), before);
    }

    /// Only Linux, because macOS usually refuses to create such names.
    #[cfg(target_os = "linux")]
    #[test]
    fn existing_files_and_directories_keep_their_names() {
        let dir = project(&[("adr/0001-x.md", VALID)]);
        let names = || -> Vec<std::ffi::OsString> {
            let mut names: Vec<_> = fs::read_dir(dir.path())
                .expect("directory")
                .map(|entry| entry.expect("entry").file_name())
                .collect();
            names.sort();
            names
        };
        let (_, report, _) = check(dir.path(), &[os(b"adr")]);
        let target = os(b"report-\xff.txt");
        let written = (Some(0), String::new(), String::new());

        // The report gets exactly the given name.
        assert_eq!(check(dir.path(), &[os(b"adr"), os(b"-o"), target]), written);
        assert_eq!(names(), [os(b".git"), os(b"adr"), target]);
        let read = || fs::read_to_string(dir.path().join(target)).expect("read");
        assert_eq!(read(), report);
        fs::write(dir.path().join(target), "old").expect("write");
        let (code, _, stderr) = check(dir.path(), &[os(b"adr"), os(b"-o"), target]);
        assert_eq!(code, Some(2));
        assert!(stderr.contains("already exists"), "{stderr}");
        assert_eq!(read(), "old");
        let args = [os(b"adr"), os(b"--force"), os(b"-o"), target];
        assert_eq!(check(dir.path(), &args), written);
        assert_eq!(names(), [os(b".git"), os(b"adr"), target]);
        assert_eq!(read(), report);

        // An existing document or directory below the root cannot be checked.
        let project = dir.path().join(os(b"p-\xff"));
        fs::create_dir_all(project.join("adr")).expect("directory");
        fs::write(project.join("adr/0001-x.md"), "# A\n\n# B\n").expect("write");
        fs::write(project.join(os(b"0002-\xff.md")), VALID).expect("write");
        for path in [
            &b"p-\xff"[..],
            b"p-\xff/adr/0001-x.md",
            b"p-\xff/0002-\xff.md",
        ] {
            let (code, stdout, stderr) = check(dir.path(), &[os(path)]);
            assert_eq!((code, stdout.as_str()), (Some(2), ""), "{path:?}");
            assert!(stderr.contains("is not valid UTF-8"), "{stderr}");
        }

        // The root itself and the configuration file can have any name.
        let config = os(b"config-\xff.toml");
        fs::write(dir.path().join(config), "[lint]\nselect = [\"MG109\"]\n").expect("write");
        let args = [
            os(b"p-\xff/adr"),
            os(b"--root"),
            os(b"p-\xff"),
            os(b"--config"),
            config,
            os(b"--format"),
            os(b"json"),
        ];
        let (code, stdout, stderr) = check(dir.path(), &args);
        assert_eq!((code, stderr.as_str()), (Some(1), ""));
        let report: serde_json::Value = serde_json::from_str(&stdout).expect("JSON");
        let findings = report["diagnostics"].as_array().expect("diagnostics");
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0]["rule_id"], "MG109");
    }
}

/// The invocations in lines of code, each from the program name to the end of
/// the command. What is piped into the program belongs to the invocation. The
/// container image counts as the program.
fn invocations(code: &str) -> Vec<String> {
    let mut commands: Vec<String> = Vec::new();
    for line in code.lines().map(str::trim) {
        match commands.last_mut() {
            // A long command in a YAML file.
            Some(command) if line.starts_with("--") => *command += &format!(" {line}"),
            _ if line.starts_with('#') => {}
            _ => commands.push(line.to_owned()),
        }
    }
    let program =
        |word: &&str| *word == "madrguard" || word.starts_with("ghcr.io/ungerts/madrguard:");
    let invocation = |command: &String| {
        let words: Vec<&str> = command.split_whitespace().collect();
        let at = words.iter().position(program)?;
        let arguments = words[at + 1..].join(" ");
        let input = match words[..at].last() {
            Some(&"|") => words[..at].join(" ") + " ",
            _ => String::new(),
        };
        (!arguments.is_empty()).then(|| format!("{input}madrguard {arguments}"))
    };
    commands.iter().filter_map(invocation).collect()
}

/// The invocations in a text, in which `is_code` recognizes lines of code.
fn invocations_in_text(text: &str, is_code: impl FnMut(&&str) -> bool) -> Vec<String> {
    let (code, prose): (Vec<&str>, Vec<&str>) = text.lines().partition(is_code);
    let prose = prose.join(" ");
    let spans = prose.split('`').skip(1).step_by(2);
    let spans = spans.filter(|span| span.starts_with("madrguard "));
    let code = code.into_iter().chain(spans);
    invocations(&code.collect::<Vec<_>>().join("\n"))
}

/// The invocations in the README and in the help of all commands, except the
/// language server, which runs until its editor ends it, and placeholders.
fn documented_invocations() -> BTreeSet<String> {
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = fs::read_to_string(readme).expect("README");
    let mut in_block = false;
    let mut found = invocations_in_text(&readme, |line| {
        let fence = line.trim_start().starts_with("```");
        in_block ^= fence;
        in_block || fence
    });
    let cli = Cli::command();
    for command in std::iter::once(&cli).chain(cli.get_subcommands()) {
        let arguments = command.get_arguments();
        let texts = arguments.flat_map(|a| [a.get_help(), a.get_long_help()]);
        let texts = texts.chain([
            command.get_about(),
            command.get_long_about(),
            command.get_after_help(),
            command.get_after_long_help(),
        ]);
        for text in texts.flatten() {
            let text = text.to_string();
            found.extend(invocations_in_text(&text, |line| line.starts_with("  ")));
        }
    }
    found.retain(|line| line != "madrguard lsp" && !line.contains('<'));
    found.into_iter().collect()
}

/// Every documented invocation with its exit code in the project of
/// `documented_invocations_have_the_expected_exit_codes`.
const DOCUMENTED: &[(&str, i32)] = &[
    ("madrguard check docs/decisions", 1),
    ("madrguard check docs/decisions/0001-use-rust.md", 1),
    ("madrguard check docs/decisions/0007-use-rust.md", 1),
    // Formats and report files.
    (
        "madrguard check docs/decisions --format json --output report.json",
        1,
    ),
    ("madrguard check docs/decisions --format github-actions", 1),
    ("madrguard check docs/decisions --format errorformat", 1),
    (
        "madrguard check docs/decisions --format sarif --output madrguard.sarif",
        1,
    ),
    (
        "madrguard check docs/decisions --format gitlab --output gl-code-quality-report.json",
        1,
    ),
    // The warning is not selected or not severe enough.
    (
        "madrguard check docs/decisions --select MG1,MG2 --ignore section-order",
        0,
    ),
    (
        "madrguard check docs/decisions --select MG1,MG2 --ignore MG113",
        0,
    ),
    ("madrguard check docs/decisions --fail-on error", 0),
    // The shared configuration sets `fail_on = "error"`.
    (
        "madrguard check docs/decisions --config .adr-standards/madrguard.toml --root . --format github-actions",
        0,
    ),
    // A review is due.
    (
        "madrguard check docs/decisions --select MG207 --fail-on info",
        1,
    ),
    // The warning can be fixed.
    ("madrguard check docs/decisions --fix", 0),
    ("madrguard check docs/decisions --check-links", 1),
    ("madrguard check docs/decisions --no-check-links", 1),
    ("madrguard check docs/decisions --verbose", 1),
    // The draft links to an ADR that only the other project, `shop`, contains.
    ("cat draft.md | madrguard check -", 0),
    (
        "cat draft.md | madrguard check - --stdin-filename docs/decisions/0012-draft.md",
        1,
    ),
    (
        "cat draft.md | madrguard check - --root ~/shop --stdin-filename docs/decisions/0012-draft.md",
        0,
    ),
    (
        "cat draft.md | madrguard check - --root ../shop --stdin-filename docs/decisions/0008-draft.md",
        0,
    ),
    (
        "cat 0007-use-rust.md | madrguard check - --stdin-filename docs/decisions/0007-use-rust.md",
        1,
    ),
    ("madrguard rules", 0),
    ("madrguard rules MG1", 0),
    ("madrguard rules MG3", 0),
    ("madrguard rules MG3 missing-title", 0),
    ("madrguard rules MG1 broken-external-link --format json", 0),
    ("madrguard rules --format markdown", 0),
    ("madrguard explain MG108", 0),
    ("madrguard explain missing-justification", 0),
];

/// A new or changed invocation in the README or the help needs an entry.
#[test]
fn documented_invocations_are_listed() {
    let listed: BTreeSet<String> = DOCUMENTED.iter().map(|(l, _)| (*l).to_owned()).collect();
    let documented = documented_invocations();
    let difference: Vec<_> = documented.symmetric_difference(&listed).collect();
    assert!(
        difference.is_empty(),
        "only documented or only in DOCUMENTED: {difference:#?}"
    );
}

/// Each invocation runs in its own copy of the project `work`, next to `shop`.
#[test]
fn documented_invocations_have_the_expected_exit_codes() {
    // The address is refused without a request.
    let warning = VALID.replace("* PostgreSQL", "- PostgreSQL").replace(
        "date: 2024-05-01",
        "date: 2024-05-01\nreview-date: 2024-06-01",
    ) + "\nSee <http://127.0.0.1:9/x>.\n";
    let draft = format!("{VALID}\nSee [Rust](0001-only-in-shop.md).\n");
    for &(line, expected) in DOCUMENTED {
        let dir = project(&[
            ("work/.git/HEAD", ""),
            // Between 0001 and 0007, numbers are missing.
            ("work/madrguard.toml", "[lint]\nignore = [\"MG504\"]\n"),
            ("work/docs/decisions/0001-use-rust.md", &warning),
            ("work/docs/decisions/0007-use-rust.md", &warning),
            ("work/draft.md", &draft),
            ("work/0007-use-rust.md", &warning),
            (
                "work/.adr-standards/madrguard.toml",
                "[lint]\nfail_on = \"error\"\n",
            ),
            ("shop/.git/HEAD", ""),
            ("shop/docs/decisions/0001-only-in-shop.md", VALID),
        ]);
        let work = dir.path().join("work");
        // The work of the shell: the pipe and the home directory.
        let home = dir.path().to_str().expect("UTF-8");
        let (input, command) = match line.split_once(" | ") {
            Some((cat, command)) => {
                let file = cat.strip_prefix("cat ").expect("cat");
                (fs::read(work.join(file)).expect("input"), command)
            }
            None => (Vec::new(), line),
        };
        let args: Vec<String> = command
            .split(' ')
            .skip(1)
            .map(|word| match word.strip_prefix("~/") {
                Some(rest) => format!("{home}/{rest}"),
                None => word.to_owned(),
            })
            .collect();
        let run = madrguard(&work).args(&args).write_stdin(input).output();
        let run = run.expect("run");
        let [stdout, stderr] = [&run.stdout, &run.stderr].map(|o| String::from_utf8_lossy(o));
        assert_eq!(
            run.status.code(),
            Some(expected),
            "{line}\n{stdout}{stderr}"
        );
        // The report goes to stdout or to the file, everything else to stderr.
        let has = |option: &str| args.iter().any(|a| a == option);
        assert_eq!(run.stdout.is_empty(), has("--output"), "{line}");
        if let Some(option) = args.iter().position(|a| a == "--output") {
            let report = fs::read(work.join(&args[option + 1])).expect("report");
            assert!(!report.is_empty(), "{line}");
        }
        let messages = has("--verbose") || has("--check-links");
        assert_eq!(stderr.is_empty(), !messages, "{line}\n{stderr}");
    }
}
