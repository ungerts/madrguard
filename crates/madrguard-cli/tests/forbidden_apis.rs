//! Checks the `clippy.toml` of every crate, which lists the APIs that the crate
//! must not use. Clippy only warns about a path that does not resolve, and says
//! nothing if the crate name in it is wrong. Therefore this test runs Clippy on
//! `forbidden_apis/violations.rs` and requires that every entry has an effect.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use toml::{Table, Value};

/// The modules of `violations.rs` that each crate forbids. It permits the others.
const FORBIDDEN: &[(&str, &[&str])] = &[
    ("madrguard-cli", &["listening", "listening_with_tokio"]),
    (
        "madrguard-core",
        &[
            "clock",
            "connecting",
            "environment",
            "file_system",
            "listening",
            "processes",
            "standard_error",
            "standard_input",
            "standard_output",
        ],
    ),
    (
        "madrguard-fs",
        &[
            "connecting",
            "listening",
            "listening_with_tokio",
            "standard_error",
            "standard_output",
        ],
    ),
    (
        "madrguard-lsp",
        &[
            "connecting",
            "listening",
            "listening_with_lsp_server",
            "listening_with_tokio",
            "standard_output",
        ],
    ),
    ("madrguard-server", &["file_system"]),
    (
        "madrguard-wasm",
        &["connecting", "file_system", "listening"],
    ),
];

const VIOLATIONS: &str = include_str!("forbidden_apis/violations.rs");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_toml(path: &Path) -> Table {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.parse()
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The entries of the lists of forbidden APIs in the `clippy.toml` of a crate.
fn entries(krate: &str) -> Vec<Table> {
    let config = read_toml(&root().join("crates").join(krate).join("clippy.toml"));
    let mut entries = Vec::new();
    for (key, value) in config {
        assert!(
            key.starts_with("disallowed-"),
            "{krate}: this test does not know the setting `{key}`"
        );
        for entry in value.as_array().expect("list") {
            let entry = entry.as_table();
            entries.push(entry.expect("entry with path and reason").clone());
        }
    }
    entries
}

fn text<'a>(entry: &'a Table, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether the API exists on the platform that runs the test.
fn exists_here(path: &str) -> bool {
    let unix = path.contains("::unix::") || path.contains("::Unix");
    let windows = path.contains("::windows::");
    (!unix || cfg!(unix)) && (!windows || cfg!(windows))
}

/// The lines of `violations.rs` that Clippy must report for these modules.
fn marked_lines(modules: &[&str]) -> BTreeSet<u64> {
    let mut module = "";
    let mut lines = BTreeSet::new();
    for (line, number) in VIOLATIONS.lines().zip(1..) {
        if let Some(name) = line.strip_prefix("mod ") {
            module = name.trim_end_matches(" {");
        }
        let marked = match line.split_once("; //~").map(|(_, on)| on.trim()) {
            Some("") => true,
            Some("unix") => cfg!(unix),
            Some("windows") => cfg!(windows),
            Some(other) => panic!("unknown marker `{other}` in line {number}"),
            None => false,
        };
        if marked && modules.contains(&module) {
            lines.insert(number);
        }
    }
    lines
}

/// A crate with the violations as its source. It uses the locked versions of
/// the workspace, which are already downloaded.
fn fixture() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("forbidden-apis");
    let workspace = read_toml(&root().join("Cargo.toml"));
    let mut manifest: Table = "[package]\nname = \"violations\"\nedition = \"2024\"\n\
         [lib]\npath = \"violations.rs\"\n[workspace]\n"
        .parse()
        .expect("manifest");
    let dependencies = ["lsp-server", "tokio"].map(|name| {
        let dependency = &workspace["workspace"]["dependencies"][name];
        (name.to_owned(), dependency.clone())
    });
    manifest.insert(
        "dependencies".into(),
        Value::Table(dependencies.into_iter().collect()),
    );
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("Cargo.toml"), manifest.to_string()).expect("manifest");
    fs::copy(root().join("Cargo.lock"), dir.join("Cargo.lock")).expect("lock file");
    fs::write(dir.join("violations.rs"), VIOLATIONS).expect("source");
    dir
}

/// Runs Clippy on the fixture with the configuration of a crate. Returns the
/// reported paths and lines.
fn clippy(fixture: &Path, krate: &str) -> (BTreeSet<String>, BTreeSet<u64>) {
    let output = Command::new(env!("CARGO"))
        .args([
            "clippy",
            "--offline",
            "--message-format=json",
            "--target-dir",
        ])
        .arg(fixture.join("target"))
        .current_dir(fixture)
        .env("CLIPPY_CONF_DIR", root().join("crates").join(krate))
        // CI turns warnings into errors, which would end the run early.
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .expect("start cargo");
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    let mut paths = BTreeSet::new();
    let mut lines = BTreeSet::new();
    let mut problems = String::new();
    for message in stdout.lines() {
        let message: serde_json::Value = serde_json::from_str(message).expect("json");
        if message["reason"] != "compiler-message" || message["target"]["name"] != "violations" {
            continue;
        }
        let message = &message["message"];
        match message["code"]["code"].as_str() {
            Some(
                "clippy::disallowed_macros"
                | "clippy::disallowed_methods"
                | "clippy::disallowed_types",
            ) => {
                let span = &message["spans"][0];
                // `println` uses `print` inside the standard library.
                if span["file_name"] != "violations.rs" {
                    continue;
                }
                let path = message["message"].as_str().expect("text").split('`').nth(1);
                paths.insert(path.expect("path in backticks").to_owned());
                lines.insert(span["line_start"].as_u64().expect("line"));
            }
            // Other lints say nothing about the configuration.
            Some(code) if code.starts_with("clippy::") => {}
            _ => problems += message["rendered"].as_str().unwrap_or_default(),
        }
    }
    assert!(
        output.status.success() && problems.is_empty(),
        "Clippy rejects crates/{krate}/clippy.toml or violations.rs \
         (is it installed? `rustup component add clippy`):\n{problems}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (paths, lines)
}

#[test]
fn every_entry_has_an_effect() {
    let fixture = fixture();
    let mut failures = Vec::new();
    for (krate, modules) in FORBIDDEN {
        let (reported, lines) = clippy(&fixture, krate);
        for entry in entries(krate) {
            let path = text(&entry, "path");
            if exists_here(path) && !reported.contains(path) {
                failures.push(format!(
                    "crates/{krate}/clippy.toml: `{path}` has no effect; \
                     it is misspelled or has no line in violations.rs"
                ));
            }
        }
        let expected = marked_lines(modules);
        assert!(!expected.is_empty(), "no violations for {krate}");
        for line in expected.symmetric_difference(&lines) {
            let problem = if lines.contains(line) {
                "rejects, although the crate may use it or the marker is missing"
            } else {
                "does not reject"
            };
            let source = VIOLATIONS.lines().nth(*line as usize - 1);
            failures.push(format!(
                "crates/{krate}/clippy.toml {problem}: {}",
                source.unwrap_or_default().trim()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_crate_has_rules() {
    let manifest = read_toml(&root().join("Cargo.toml"));
    let members = manifest["workspace"]["members"].as_array().expect("list");
    let members: BTreeSet<_> = members.iter().filter_map(Value::as_str).collect();
    let covered: Vec<_> = FORBIDDEN
        .iter()
        .map(|(krate, _)| format!("crates/{krate}"))
        .collect();
    assert_eq!(members, covered.iter().map(String::as_str).collect());
}

#[test]
fn every_entry_names_its_source() {
    let decisions: Vec<_> = fs::read_dir(root().join("docs/decisions"))
        .expect("decisions")
        .map(|file| file.expect("file").file_name().into_string().expect("name"))
        .collect();
    for (krate, _) in FORBIDDEN {
        for entry in entries(krate) {
            let reason = text(&entry, "reason");
            let adrs: Vec<_> = reason
                .split("ADR ")
                .skip(1)
                .map(|rest| rest.chars().take(4).collect::<String>() + "-")
                .collect();
            assert!(
                (!adrs.is_empty() || reason.contains("docs/architecture.md"))
                    && adrs
                        .iter()
                        .all(|adr| decisions.iter().any(|file| file.starts_with(adr))),
                "crates/{krate}/clippy.toml: the reason of `{}` names no existing ADR \
                 or document: `{reason}`",
                text(&entry, "path")
            );
        }
    }
}
