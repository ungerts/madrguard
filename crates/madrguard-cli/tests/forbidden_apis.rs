//! Checks the `clippy.toml` of every crate, which lists the APIs that the crate
//! must not use. Clippy only warns about a path that does not resolve, and says
//! nothing if the crate name in it is wrong. Therefore this test runs Clippy on
//! `forbidden_apis/violations.rs` and requires that every entry has an effect.
//!
//! It also finds every attribute that changes the level of these lints. Each one
//! needs an ADR or an entry in `exceptions/list.toml` (ADR 0021).

mod exceptions;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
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

/// Permanent exceptions, each with the ADR that permits it. They are no entries of
/// `exceptions/list.toml`, which is for temporary ones. Only the maintainer adds one,
/// also in test code, for which ADR 0021 permits them.
const PERMANENT: &[(&str, &str, &str)] = &[
    (
        "crates/madrguard-cli/src/output.rs",
        "let _listener",
        "0021",
    ),
    ("crates/madrguard-cli/tests/cli.rs", "fn serve", "0021"),
    ("crates/madrguard-server/src/main.rs", "fn read", "0020"),
    (
        "crates/madrguard-server/tests/process.rs",
        "fn directory",
        "0021",
    ),
];

/// The lints that reject forbidden APIs, their former names, the groups that contain
/// them, and the lint that reports an exception without violation.
const LINTS: &[&str] = &[
    "clippy::all",
    "clippy::disallowed_macros",
    "clippy::disallowed_method",
    "clippy::disallowed_methods",
    "clippy::disallowed_type",
    "clippy::disallowed_types",
    "clippy::style",
    "unfulfilled_lint_expectations",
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

/// An attribute that changes the level of the lints: its line, and the item behind
/// it, such as `fn read`. Without an item, the attribute has a form that is never
/// permitted.
type Attribute = (usize, Option<String>);

/// Whether the content of an attribute changes the level of one of the lints, also
/// inside `cfg_attr`. To forbid them is no exception.
fn names_lint(tokens: TokenStream) -> bool {
    let mut level = String::new();
    tokens.into_iter().any(|token| match token {
        TokenTree::Group(group) if ["allow", "expect", "warn"].contains(&level.as_str()) => {
            let lints = group.stream().to_string().replace(' ', "");
            lints.split(',').any(|lint| LINTS.contains(&lint.trim()))
        }
        TokenTree::Group(group) => names_lint(group.stream()),
        token => {
            level = token.to_string();
            false
        }
    })
}

/// The function, variable or type at the beginning of `tokens`.
fn item(tokens: &[TokenTree]) -> Option<String> {
    let mut tokens = tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            // Another attribute
            TokenTree::Punct(punct) if punct.as_char() == '#' => drop(tokens.next()),
            // `pub(crate)` and `extern "C"`
            TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis => {}
            TokenTree::Literal(_) => {}
            TokenTree::Ident(kind) => match kind.to_string().as_str() {
                "async" | "extern" | "pub" | "unsafe" => {}
                "const" if tokens.peek().is_some_and(|next| is_modifier(next)) => {}
                kind @ ("const" | "enum" | "fn" | "let" | "static" | "struct" | "type") => {
                    let name = tokens.find(|token| token.to_string() != "mut");
                    return match name {
                        Some(TokenTree::Ident(name)) => Some(format!("{kind} {name}")),
                        _ => None,
                    };
                }
                _ => return None,
            },
            _ => return None,
        }
    }
    None
}

/// Whether `const` before this token belongs to a function.
fn is_modifier(token: &TokenTree) -> bool {
    ["async", "extern", "fn", "unsafe"].contains(&token.to_string().as_str())
}

fn attributes(tokens: TokenStream) -> Vec<Attribute> {
    let tokens: Vec<_> = tokens.into_iter().collect();
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else {
            continue;
        };
        let before = |distance: usize| {
            let token = index.checked_sub(distance).map(|index| &tokens[index]);
            token.map(ToString::to_string).unwrap_or_default()
        };
        let is_inner = before(1) == "!" && before(2) == "#";
        if group.delimiter() != Delimiter::Bracket || !(is_inner || before(1) == "#") {
            found.extend(attributes(group.stream()));
        } else if names_lint(group.stream()) {
            let first = group.stream().into_iter().next();
            let is_expect = first.is_some_and(|first| first.to_string() == "expect");
            let item = item(&tokens[index + 1..]).filter(|_| is_expect && !is_inner);
            found.push((group.span_open().start().line, item));
        }
    }
    found
}

/// Compares the attributes in a file with the exceptions for it, in both directions.
fn check_attributes(file: &str, text: &str, mut permitted: Vec<&str>) -> Vec<String> {
    let tokens = text.parse().unwrap_or_else(|e| panic!("{file}: {e}"));
    let mut failures = Vec::new();
    for (line, item) in attributes(tokens) {
        let Some(item) = item else {
            failures.push(format!(
                "{file}:{line}: the attribute can hide the use of a forbidden API. For another \
                 lint, name only that lint. An exception has the form `#[expect(clippy::\
                 disallowed_methods, reason = \"...\")]` on a function, a variable or a type"
            ));
            continue;
        };
        // Each exception permits one attribute.
        match permitted.iter().position(|permitted| *permitted == item) {
            Some(index) => drop(permitted.remove(index)),
            None => failures.push(format!(
                "{file}:{line}: the exception for `{item}` is not permitted; use no forbidden \
                 API. Only the maintainer decides on exceptions, see \"Architecture exceptions\" \
                 in CONTRIBUTING.md"
            )),
        }
    }
    let unused = permitted.into_iter();
    failures.extend(unused.map(|item| {
        format!(
            "the exception for `{file}: {item}` has no attribute in the code; remove it from {} \
             or from the constants of the test forbidden_apis",
            exceptions::LIST
        )
    }));
    failures
}

/// The Rust files in a directory, without build output, relative to the root.
fn rust_files(directory: &str, files: &mut BTreeSet<String>) {
    for entry in fs::read_dir(root().join(directory)).expect("directory") {
        let entry = entry.expect("entry");
        let name = entry.file_name().into_string().expect("name");
        let path = format!("{directory}/{name}");
        if entry.file_type().expect("type").is_dir() {
            if name != "target" && name != "node_modules" {
                rust_files(&path, files);
            }
        } else if name.ends_with(".rs") {
            files.insert(path);
        }
    }
}

#[test]
fn every_exception_is_permitted_and_exists() {
    let listed = exceptions::places("forbidden_apis");
    let listed = listed.iter().map(|(file, item)| (&**file, &**item));
    let permanent = PERMANENT.iter().map(|(file, item, _)| (*file, *item));
    let permitted: Vec<_> = listed.chain(permanent).collect();

    let mut files = BTreeSet::new();
    rust_files("crates", &mut files);
    let mut failures = Vec::new();
    for (file, item) in &permitted {
        if !files.contains(*file) {
            failures.push(format!(
                "the exception for `{file}: {item}`: no such source file"
            ));
        }
    }
    for file in &files {
        let text = fs::read_to_string(root().join(file)).expect(file);
        let items = permitted.iter().filter(|(of, _)| of == file);
        let items = items.map(|(_, item)| *item).collect();
        failures.extend(check_attributes(file, &text, items));
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[test]
fn attributes_need_an_exception() {
    for attribute in [
        "#[expect(clippy::disallowed_methods)]",
        "#[expect(\n    clippy::disallowed_types,\n    reason = \"a, b\"\n)]",
        "#[inline] #[expect(unused, clippy::disallowed_macros)] #[must_use]",
    ] {
        for (item, name) in [
            ("fn f() {}", "fn f"),
            ("pub(crate) const unsafe extern \"C\" fn f() {}", "fn f"),
            ("const F: File = f();", "const F"),
            ("mod m { impl T { pub async fn f() {} } }", "fn f"),
            ("fn g() { let mut f = 1; }", "let f"),
            ("macro_rules! m { () => { fn f() {} } }", "fn f"),
        ] {
            // Directly in front of the item that `name` names
            let start = ["pub", "const", "let", "fn f"];
            let start = start.iter().filter_map(|start| item.find(start)).min();
            let (before, item) = item.split_at(start.expect("item"));
            let text = format!("{before}{attribute} {item}");
            assert_eq!(check_attributes("a.rs", &text, vec![name]), [""; 0]);
            let failures = check_attributes("a.rs", &text, Vec::new());
            assert_eq!(failures.len(), 1, "{text}: {failures:#?}");
            assert!(failures[0].contains(&format!("`{name}` is not permitted")));
            // A second one in the same place needs its own exception.
            let failures = check_attributes("a.rs", &format!("{text} {text}"), vec![name]);
            assert_eq!(failures.len(), 1, "{text}: {failures:#?}");
        }
    }
    let failures = check_attributes("a.rs", "fn f() {}", vec!["fn f"]);
    assert_eq!(failures.len(), 1);
    assert!(failures[0].contains("has no attribute"));
}

#[test]
fn attributes_in_other_forms_fail() {
    for text in [
        "#[allow(clippy::disallowed_methods)] fn f() {}",
        "#[warn(clippy::disallowed_methods)] fn f() {}",
        "#![allow(clippy::disallowed_methods)] fn f() {}",
        "#![expect(clippy::disallowed_methods)] fn f() {}",
        "#[allow(unused, clippy :: style)] fn f() {}",
        "#[allow(clippy::all)] fn f() {}",
        "#[allow(unfulfilled_lint_expectations)] fn f() {}",
        "#[allow(clippy::disallowed_method)] fn f() {}",
        "#[cfg_attr(unix, inline, expect(clippy::disallowed_types))] fn f() {}",
        "#[cfg_attr(unix, cfg_attr(test, allow(clippy::disallowed_types)))] fn f() {}",
        "#[expect(clippy::disallowed_methods)] mod f {}",
        "#[expect(clippy::disallowed_methods)] impl F {}",
        "fn f() { #[expect(clippy::disallowed_methods)] g(); }",
    ] {
        let permitted = vec!["fn f"];
        let failures = check_attributes("a.rs", text, permitted);
        assert!(failures[0].contains("a.rs:1: the attribute can hide"));
    }
}

#[test]
fn attributes_for_other_lints_pass() {
    let text = "#![allow(dead_code)] #[deny(clippy::disallowed_methods)] fn f() {} \
                /// #[allow(clippy::disallowed_methods)]\n\
                #[expect(clippy::mutable_key_type, reason = \"clippy::style\")] fn g() {} \
                fn h() { allow(clippy::all); \"#[allow(clippy::all)]\"; }";
    assert_eq!(check_attributes("a.rs", text, Vec::new()), [""; 0]);
}

#[test]
fn permanent_exceptions_name_their_decision() {
    for (file, item, adr) in PERMANENT {
        let mut decisions = fs::read_dir(root().join("docs/decisions")).expect("decisions");
        let prefix = format!("{adr}-");
        let exists = decisions.any(|decision| {
            let name = decision.expect("file").file_name();
            name.to_string_lossy().starts_with(&prefix)
        });
        assert!(exists, "{file}: {item}: there is no ADR {adr}");
    }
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
