//! Checks the dependencies of every crate against the rules below, and that the
//! table in `docs/architecture.md` shows the same rules.
//!
//! Direct dependencies come from the manifests (`cargo metadata --no-deps`),
//! which include optional and target-specific ones. Transitive dependencies come
//! from `Cargo.lock`, which covers all platforms and needs no downloads. It also
//! covers the features that any crate of the workspace enables, so it can name
//! more crates than `cargo tree -p`, but never fewer.
//!
//! A dependency with an entry in `exceptions/list.toml` counts as absent, with
//! everything that it brings along.

mod exceptions;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use toml::Table;

/// The direct dependencies of a crate: these and no others. Names are those
/// of the packages, also if a manifest renames them.
struct Rule {
    krate: &'static str,
    normal: &'static [&'static str],
    test: &'static [&'static str],
    build: &'static [&'static str],
    source: &'static str,
}

const RULES: &[Rule] = &[
    Rule {
        krate: "madrguard-cli",
        normal: &[
            "clap",
            "madrguard-core",
            "madrguard-fs",
            "madrguard-lsp",
            "reqwest",
            "same-file",
            "serde",
            "serde_json",
            "thiserror",
            "tokio",
            "winapi-util",
        ],
        test: &[
            "assert_cmd",
            "insta",
            "jsonschema",
            "predicates",
            "proc-macro2",
            "tempfile",
            "toml",
        ],
        build: &[],
        source: "ADR 0002, ADR 0020: no HTTP server",
    },
    Rule {
        krate: "madrguard-core",
        normal: &[
            "globset",
            "pulldown-cmark",
            "regex",
            "saphyr-parser",
            "serde",
            "thiserror",
            "toml",
        ],
        test: &["serde_json"],
        build: &[],
        source: "ADR 0002, ADR 0003: no other crate of the workspace and no I/O",
    },
    Rule {
        krate: "madrguard-fs",
        normal: &["ignore", "madrguard-core", "thiserror"],
        test: &["tempfile"],
        build: &[],
        source: "ADR 0002, docs/architecture.md: no network access",
    },
    Rule {
        krate: "madrguard-lsp",
        normal: &[
            "lsp-server",
            "lsp-types",
            "madrguard-core",
            "madrguard-fs",
            "serde",
            "serde_json",
            "thiserror",
        ],
        test: &["tempfile"],
        build: &[],
        source: "ADR 0002, ADR 0018: no network access",
    },
    Rule {
        krate: "madrguard-server",
        normal: &[
            "axum",
            "clap",
            "jsonwebtoken",
            "madrguard-core",
            "reqwest",
            "serde",
            "serde_json",
            "thiserror",
            "tokio",
            "toml",
            "tower-http",
            "uuid",
        ],
        test: &[
            "assert_cmd",
            "aws-lc-rs",
            "futures-core",
            "jsonschema",
            "predicates",
            "serde_yaml_ng",
            "tempfile",
            "tower",
        ],
        build: &[],
        source: "ADR 0002, ADR 0020: independent of the CLI",
    },
    Rule {
        krate: "madrguard-wasm",
        normal: &[
            "madrguard-core",
            "serde",
            "serde-wasm-bindgen",
            "wasm-bindgen",
        ],
        test: &["serde_json", "wasm-bindgen-test"],
        build: &[],
        source: "ADR 0002, ADR 0013: only bindings over the core",
    },
];

/// Everything that `madrguard-core` depends on, directly or not, also in tests.
/// A list of permitted crates, because a list of forbidden ones would neither
/// know every async runtime nor notice a misspelled name.
const CORE_REACHES: &[&str] = &[
    "aho-corasick",
    "allocator-api2",
    "arraydeque",
    "bitflags",
    "bstr",
    "equivalent",
    "foldhash",
    "globset",
    "hashbrown",
    "indexmap",
    "itoa",
    "log",
    "memchr",
    "proc-macro2",
    "pulldown-cmark",
    "quote",
    "regex",
    "regex-automata",
    "regex-syntax",
    "saphyr-parser",
    "serde",
    "serde_core",
    "serde_derive",
    "serde_json",
    "serde_spanned",
    "syn",
    "thiserror",
    "thiserror-impl",
    "toml",
    "toml_datetime",
    "toml_parser",
    "toml_writer",
    "unicase",
    "unicode-ident",
    "winnow",
    "zmij",
];

/// What the program `madrguard` must not contain, not even indirectly (ADR 0020).
const CLI_NEVER_REACHES: &[&str] = &["axum", "jsonwebtoken", "madrguard-server"];

const THIS_FILE: &str = "crates/madrguard-cli/tests/dependencies.rs";
const DOCUMENT: &str = "docs/architecture.md";
const TABLE_HEAD: &str = "| Crate | Depends on | Only in tests | Must not contain |";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Normal,
    Test,
    Build,
}

impl Kind {
    fn section(self) -> &'static str {
        match self {
            Kind::Normal => "dependencies",
            Kind::Test => "dev-dependencies",
            Kind::Build => "build-dependencies",
        }
    }
}

/// The direct dependencies of each crate.
type Direct = BTreeMap<String, BTreeSet<(Kind, String)>>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn metadata() -> Value {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version=1", "--no-deps", "--offline"])
        .current_dir(root())
        .output()
        .expect("start cargo");
    assert!(
        output.status.success(),
        "cargo metadata failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json")
}

fn lock() -> Table {
    read("Cargo.lock").parse().expect("Cargo.lock")
}

/// The dependencies in the manifests of all workspace members.
fn direct(metadata: &Value) -> Direct {
    let members = metadata["workspace_members"].as_array().expect("members");
    let packages = metadata["packages"].as_array().expect("packages");
    let mut direct = Direct::new();
    for package in packages.iter().filter(|p| members.contains(&p["id"])) {
        let dependencies = package["dependencies"].as_array().expect("dependencies");
        let dependencies = dependencies.iter().map(|dependency| {
            let kind = match dependency["kind"].as_str() {
                None => Kind::Normal,
                Some("dev") => Kind::Test,
                Some("build") => Kind::Build,
                Some(other) => panic!("unknown kind of dependency `{other}`"),
            };
            (kind, dependency["name"].as_str().expect("name").to_owned())
        });
        let krate = package["name"].as_str().expect("name").to_owned();
        direct.insert(krate, dependencies.collect());
    }
    assert_eq!(direct.len(), members.len(), "a member has no package");
    direct
}

/// The dependencies without those that have an exception.
fn except(direct: &Direct, places: &[(String, String)]) -> Direct {
    let mut direct = direct.clone();
    for (krate, dependencies) in &mut direct {
        let file = format!("crates/{krate}/Cargo.toml");
        dependencies.retain(|(kind, name)| {
            let place = format!("{}.{name}", kind.section());
            !places.contains(&(file.clone(), place))
        });
    }
    direct
}

fn permitted(rules: &[Rule]) -> Direct {
    let mut permitted = Direct::new();
    for rule in rules {
        let kinds = [
            (Kind::Normal, rule.normal),
            (Kind::Test, rule.test),
            (Kind::Build, rule.build),
        ];
        let dependencies = kinds
            .into_iter()
            .flat_map(|(kind, names)| names.iter().map(move |name| (kind, (*name).to_owned())));
        let previous = permitted.insert(rule.krate.to_owned(), dependencies.collect());
        assert!(previous.is_none(), "two rules for {}", rule.krate);
    }
    permitted
}

/// Compares the manifests with the rules, in both directions.
fn check_direct(rules: &[Rule], actual: &Direct) -> Vec<String> {
    let permitted = permitted(rules);
    let mut failures = Vec::new();
    for krate in actual
        .keys()
        .filter(|krate| !permitted.contains_key(*krate))
    {
        failures.push(format!(
            "{krate}: the crate has no rule; decide what it may depend on and add it to \
             RULES in {THIS_FILE} and to the table in {DOCUMENT}"
        ));
    }
    for rule in rules {
        let (krate, source) = (rule.krate, rule.source);
        let Some(actual) = actual.get(krate) else {
            failures.push(format!(
                "{krate}: the rule matches no crate of the workspace; correct or remove it in \
                 RULES in {THIS_FILE}"
            ));
            continue;
        };
        for (kind, name) in actual.difference(&permitted[krate]) {
            failures.push(format!(
                "{krate}: `{name}` is not permitted in [{}] ({source}); remove it from \
                 crates/{krate}/Cargo.toml. If the architecture permits it, add it to RULES in \
                 {THIS_FILE} and to the table in {DOCUMENT}",
                kind.section()
            ));
        }
        for (kind, name) in permitted[krate].difference(actual) {
            failures.push(format!(
                "{krate}: `{name}` is permitted in [{}] ({source}), but crates/{krate}/Cargo.toml \
                 does not use it; correct or remove it in RULES in {THIS_FILE} and in the table \
                 in {DOCUMENT}",
                kind.section()
            ));
        }
    }
    failures
}

/// The rules as the table in the documentation shows them.
fn documented(document: &str) -> Direct {
    let mut lines = document.lines().skip_while(|line| *line != TABLE_HEAD);
    assert!(
        lines.next().is_some(),
        "{DOCUMENT} has no table `{TABLE_HEAD}`"
    );
    let mut documented = Direct::new();
    for row in lines.skip(1).take_while(|line| line.starts_with('|')) {
        let cells: Vec<_> = row.split('|').map(str::trim).collect();
        let krate = cells[1].trim_matches('`').to_owned();
        let mut dependencies = BTreeSet::new();
        for (cell, kind) in [(cells[2], Kind::Normal), (cells[3], Kind::Test)] {
            for entry in cell.split(',').map(str::trim).filter(|e| !e.is_empty()) {
                let (name, note) = entry.split_once(" (").unwrap_or((entry, ""));
                // The crates of the workspace appear as `core`, `fs` and `lsp`.
                let name = match name.strip_prefix('`') {
                    Some(name) => name.trim_end_matches('`').to_owned(),
                    None => format!("madrguard-{name}"),
                };
                let build = note == "build script)";
                dependencies.insert((if build { Kind::Build } else { kind }, name));
            }
        }
        let previous = documented.insert(krate.clone(), dependencies);
        assert!(previous.is_none(), "{DOCUMENT}: two rows for {krate}");
    }
    documented
}

/// Compares the documentation with the rules, in both directions.
fn check_documented(rules: &[Rule], documented: &Direct) -> Vec<String> {
    let permitted = permitted(rules);
    let mut failures = Vec::new();
    let crates: BTreeSet<_> = permitted.keys().chain(documented.keys()).collect();
    for krate in crates {
        let (Some(rule), Some(row)) = (permitted.get(krate), documented.get(krate)) else {
            failures.push(format!(
                "{krate}: only one of RULES in {THIS_FILE} and the table in {DOCUMENT} has an \
                 entry for the crate; correct the wrong one"
            ));
            continue;
        };
        for (kind, name) in rule.symmetric_difference(row) {
            let (place, other) = if row.contains(&(*kind, name.clone())) {
                ("the table in docs/architecture.md", "RULES")
            } else {
                ("RULES", "the table in docs/architecture.md")
            };
            failures.push(format!(
                "{krate}: {place} permits `{name}` in [{}], {other} does not; correct \
                 {DOCUMENT} or RULES in {THIS_FILE}",
                kind.section()
            ));
        }
    }
    failures
}

/// The packages that a crate depends on through these kinds of dependencies, each
/// with one path that leads to it. Only the dependencies of the crate itself can
/// be needed for its tests, never those of its dependencies.
fn reachable(
    krate: &str,
    kinds: &[Kind],
    direct: &Direct,
    lock: &Table,
) -> BTreeMap<String, String> {
    let text = |package: &toml::Value, key: &str| {
        let value = package.get(key).and_then(toml::Value::as_str);
        value.unwrap_or_default().to_owned()
    };
    let packages = lock["package"].as_array().expect("packages");
    let mut found = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::from([(krate.to_owned(), krate.to_owned())]);
    while let Some((reference, path)) = queue.pop_front() {
        // `name`, or `name version` if there are several versions.
        let mut parts = reference.split(' ');
        let (name, version) = (parts.next().expect("name"), parts.next());
        let mut known = false;
        for (index, package) in packages.iter().enumerate() {
            if text(package, "name") != name
                || version.is_some_and(|version| text(package, "version") != version)
            {
                continue;
            }
            known = true;
            if !visited.insert(index) {
                continue;
            }
            let kinds = if name == krate {
                kinds
            } else {
                &[Kind::Normal, Kind::Build]
            };
            let dependencies = package.get("dependencies").and_then(toml::Value::as_array);
            for dependency in dependencies.into_iter().flatten() {
                let dependency = dependency.as_str().expect("dependency");
                let next = dependency.split(' ').next().expect("name");
                // The lock file does not tell the kinds, the manifests do.
                let followed = direct.get(name).is_none_or(|direct| {
                    kinds
                        .iter()
                        .any(|kind| direct.contains(&(*kind, next.to_owned())))
                });
                if followed {
                    let path = format!("{path} -> {next}");
                    found.entry(next.to_owned()).or_insert(path.clone());
                    queue.push_back((dependency.to_owned(), path));
                }
            }
        }
        assert!(known, "Cargo.lock has no package `{reference}`");
    }
    found
}

/// Compares everything that the core depends on with the list, in both directions.
fn check_core(permitted: &[&str], direct: &Direct, lock: &Table) -> Vec<String> {
    let krate = "madrguard-core";
    let kinds = [Kind::Normal, Kind::Test, Kind::Build];
    let found = reachable(krate, &kinds, direct, lock);
    let mut failures = Vec::new();
    for (name, path) in &found {
        // What a crate that is not permitted brings along is no separate failure.
        let mut before = path.split(" -> ").skip(1).take_while(|other| other != name);
        if !permitted.contains(&name.as_str()) && before.all(|name| permitted.contains(&name)) {
            failures.push(format!(
                "{krate}: `{name}` is not permitted ({path}). The core must not contain an async \
                 runtime, an HTTP or terminal crate, or perform I/O (ADR 0002, ADR 0003); change \
                 crates/{krate}/Cargo.toml. If `{name}` is none of these, add it to CORE_REACHES \
                 in {THIS_FILE}"
            ));
        }
    }
    for name in permitted.iter().filter(|name| !found.contains_key(**name)) {
        failures.push(format!(
            "{krate}: `{name}` is permitted, but the core does not depend on it; correct or \
             remove it in CORE_REACHES in {THIS_FILE}"
        ));
    }
    failures
}

/// Checks that the CLI contains none of these packages. Each of them must exist,
/// otherwise a misspelled name would forbid nothing.
fn check_cli(forbidden: &[&str], direct: &Direct, lock: &Table) -> Vec<String> {
    let krate = "madrguard-cli";
    let found = reachable(krate, &[Kind::Normal, Kind::Build], direct, lock);
    let packages = lock["package"].as_array().expect("packages");
    let mut failures = Vec::new();
    for name in forbidden {
        if let Some(path) = found.get(*name) {
            failures.push(format!(
                "{krate}: `{name}` is not permitted ({path}). The CLI must not contain a web \
                 service (ADR 0020); remove the dependency that leads to it from the Cargo.toml \
                 of a crate in this path"
            ));
        }
        let name_of = |package: &toml::Value| package["name"].as_str() == Some(*name);
        if !packages.iter().any(name_of) {
            failures.push(format!(
                "{krate}: the forbidden package `{name}` does not exist in Cargo.lock, so the \
                 rule has no effect; correct or replace it in CLI_NEVER_REACHES in {THIS_FILE}"
            ));
        }
    }
    failures
}

fn assert_none(failures: &[String]) {
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

/// The dependencies to check.
fn actual() -> Direct {
    except(&direct(&metadata()), &exceptions::places("dependencies"))
}

#[test]
fn manifests_follow_the_rules() {
    assert_none(&check_direct(RULES, &actual()));
}

#[test]
fn every_exception_is_needed() {
    let (direct, lock) = (direct(&metadata()), lock());
    let check = |places: &[_]| {
        let direct = except(&direct, places);
        [
            check_direct(RULES, &direct),
            check_core(CORE_REACHES, &direct, &lock),
            check_cli(CLI_NEVER_REACHES, &direct, &lock),
        ]
        .concat()
    };
    let places = exceptions::places("dependencies");
    assert_none(&exceptions::unused(&places, check));
}

#[test]
fn documentation_shows_the_rules() {
    assert_none(&check_documented(RULES, &documented(&read(DOCUMENT))));
}

#[test]
fn core_reaches_only_permitted_packages() {
    assert_none(&check_core(CORE_REACHES, &actual(), &lock()));
}

#[test]
fn cli_contains_no_web_service() {
    assert_none(&check_cli(CLI_NEVER_REACHES, &actual(), &lock()));
}

// Tests of the comparisons with constructed metadata

const EXAMPLE_RULES: &[Rule] = &[
    Rule {
        krate: "madrguard-core",
        normal: &["serde"],
        test: &["serde_json"],
        build: &["cc"],
        source: "ADR 0003",
    },
    Rule {
        krate: "madrguard-fs",
        normal: &["madrguard-core"],
        test: &[],
        build: &[],
        source: "ADR 0002",
    },
];

/// Metadata of crates with dependencies in the form (crate, kind, name).
fn example(crates: &[&str], dependencies: &[(&str, Option<&str>, &str)]) -> Direct {
    let package = |krate: &&str| {
        let dependencies = dependencies.iter().filter(|(of, ..)| of == krate);
        let dependencies: Vec<_> = dependencies
            .map(|(_, kind, name)| json!({ "name": name, "kind": kind, "target": null }))
            .collect();
        json!({ "id": krate, "name": krate, "dependencies": dependencies })
    };
    direct(&json!({
        "workspace_members": crates,
        "packages": crates.iter().map(package).collect::<Vec<_>>(),
    }))
}

const MEMBERS: &[&str] = &["madrguard-core", "madrguard-fs"];
const PERMITTED: &[(&str, Option<&str>, &str)] = &[
    ("madrguard-core", None, "serde"),
    ("madrguard-core", Some("dev"), "serde_json"),
    ("madrguard-core", Some("build"), "cc"),
    ("madrguard-fs", None, "madrguard-core"),
];

/// Requires exactly one failure, which contains all of these texts.
fn assert_one(failures: &[String], texts: &[&str]) {
    assert_eq!(failures.len(), 1, "{failures:#?}");
    for text in texts {
        assert!(
            failures[0].contains(text),
            "no `{text}` in: {}",
            failures[0]
        );
    }
}

#[test]
fn permitted_dependencies_pass() {
    assert_none(&check_direct(EXAMPLE_RULES, &example(MEMBERS, PERMITTED)));
}

#[test]
fn forbidden_dependencies_fail() {
    for (krate, kind, name, section, source) in [
        (
            "madrguard-core",
            None,
            "tokio",
            "[dependencies]",
            "ADR 0003",
        ),
        (
            "madrguard-core",
            None,
            "madrguard-fs",
            "[dependencies]",
            "ADR 0003",
        ),
        (
            "madrguard-fs",
            None,
            "reqwest",
            "[dependencies]",
            "ADR 0002",
        ),
        (
            "madrguard-fs",
            Some("dev"),
            "insta",
            "[dev-dependencies]",
            "ADR 0002",
        ),
        (
            "madrguard-fs",
            Some("build"),
            "cc",
            "[build-dependencies]",
            "ADR 0002",
        ),
        // Permitted, but only in tests
        (
            "madrguard-core",
            None,
            "serde_json",
            "[dependencies]",
            "ADR 0003",
        ),
    ] {
        let dependencies = [PERMITTED, &[(krate, kind, name)]].concat();
        let failures = check_direct(EXAMPLE_RULES, &example(MEMBERS, &dependencies));
        let manifest = format!("crates/{krate}/Cargo.toml");
        let name = format!("`{name}` is not permitted");
        assert_one(&failures, &[krate, &name, section, source, &manifest]);
    }
}

#[test]
fn exceptions_permit_one_dependency_and_must_be_needed() {
    let forbidden = ("madrguard-fs", None, "reqwest");
    let place = |place: &str| ("crates/madrguard-fs/Cargo.toml".into(), place.into());
    let with = example(MEMBERS, &[PERMITTED, &[forbidden]].concat());
    let without = example(MEMBERS, PERMITTED);
    let check =
        |direct: &Direct, places: &[_]| check_direct(EXAMPLE_RULES, &except(direct, places));
    let unused =
        |direct: &Direct, places: &[_]| exceptions::unused(places, |places| check(direct, places));

    let valid = [place("dependencies.reqwest")];
    assert_none(&check(&with, &valid));
    assert_none(&unused(&with, &valid));
    assert_one(
        &unused(&without, &valid),
        &["dependencies.reqwest", "not needed"],
    );
    // Another section, and a dependency that the rules permit
    for other in [
        "dev-dependencies.reqwest",
        "dependencies.madrguard-core",
        "reqwest",
    ] {
        let other = [place(other)];
        assert!(!check(&with, &other).is_empty());
        assert_one(&unused(&with, &other), &["not needed"]);
    }
    // The same dependency of another crate
    let other = [(
        "crates/madrguard-lsp/Cargo.toml".into(),
        "dependencies.reqwest".into(),
    )];
    assert!(!check(&with, &other).is_empty());
}

#[test]
fn renamed_optional_and_target_specific_dependencies_count() {
    let actual = direct(&json!({
        "workspace_members": ["a"],
        "packages": [{ "id": "a", "name": "a", "dependencies": [{
            "name": "tokio", "rename": "serde", "kind": null, "optional": true,
            "target": "cfg(target_os = \"none\")",
        }]}],
    }));
    assert_eq!(
        actual["a"],
        BTreeSet::from([(Kind::Normal, "tokio".into())])
    );
}

#[test]
fn crates_without_rule_fail() {
    let members = [MEMBERS, &["madrguard-new"]].concat();
    let failures = check_direct(EXAMPLE_RULES, &example(&members, PERMITTED));
    assert_one(
        &failures,
        &["madrguard-new: the crate has no rule", THIS_FILE],
    );
}

#[test]
fn unused_entries_fail() {
    let failures = check_direct(EXAMPLE_RULES, &example(MEMBERS, &PERMITTED[1..]));
    let texts = ["madrguard-core: `serde`", "does not use it", THIS_FILE];
    assert_one(&failures, &texts);

    let failures = check_direct(EXAMPLE_RULES, &example(&MEMBERS[..1], PERMITTED));
    assert_one(&failures, &["madrguard-fs: the rule matches no crate"]);
}

#[test]
fn differences_to_the_documentation_fail() {
    let rows = "| `madrguard-core` | `serde` (note), `cc` (build script) | `serde_json` | I/O |\n\
                | `madrguard-fs` | core | | network |";
    let check = |rows: &str| {
        let document = format!("Text\n\n{TABLE_HEAD}\n|---|---|---|---|\n{rows}\n\nText | x");
        check_documented(EXAMPLE_RULES, &documented(&document))
    };
    assert_none(&check(rows));
    let added = check(&rows.replace("| core |", "| core, `ignore` |"));
    let table = "the table in docs/architecture.md permits `ignore`";
    assert_one(&added, &["madrguard-fs", table, DOCUMENT]);
    let removed = check(&rows.replace("| `serde_json` |", "| |"));
    assert_one(&removed, &["madrguard-core", "RULES permits `serde_json`"]);
    let no_row = check(rows.lines().next().expect("row"));
    assert_one(&no_row, &["madrguard-fs", "only one of"]);
    let new_row = check(&format!("{rows}\n| `madrguard-old` | core | | |"));
    assert_one(&new_row, &["madrguard-old", "only one of"]);
}

/// `madrguard-cli` contains `client`, which contains `axum 1.0.0`; its tests need
/// `mock`, and those of `madrguard-core` need `runtime`.
fn example_graph() -> (Direct, Table) {
    let direct = example(
        &["madrguard-cli", "madrguard-core"],
        &[
            ("madrguard-cli", None, "madrguard-core"),
            ("madrguard-cli", None, "client"),
            ("madrguard-cli", Some("dev"), "mock"),
            ("madrguard-core", Some("dev"), "runtime"),
        ],
    );
    let lock = r#"
        package = [
            { name = "madrguard-cli", dependencies = ["client", "madrguard-core", "mock"] },
            { name = "madrguard-core", dependencies = ["runtime"] },
            { name = "client", dependencies = ["axum 1.0.0"] },
            { name = "mock", dependencies = ["axum 2.0.0"] },
            { name = "axum", version = "1.0.0" },
            { name = "axum", version = "2.0.0", dependencies = ["only-2"] },
            { name = "only-2" },
            { name = "runtime", dependencies = ["mio"] },
            { name = "mio" },
        ]"#;
    (direct, lock.parse().expect("toml"))
}

#[test]
fn transitive_dependencies_of_the_core_are_checked() {
    let (direct, lock) = example_graph();
    assert_none(&check_core(&["runtime", "mio"], &direct, &lock));
    let failures = check_core(&["runtime"], &direct, &lock);
    let path = "`mio` is not permitted (madrguard-core -> runtime -> mio)";
    assert_one(&failures, &[path, "ADR 0003", THIS_FILE]);
    let failures = check_core(&[], &direct, &lock);
    assert_one(&failures, &["`runtime` is not permitted"]);
    let failures = check_core(&["runtime", "mio", "moi"], &direct, &lock);
    assert_one(&failures, &["`moi` is permitted, but", THIS_FILE]);
}

#[test]
fn transitive_dependencies_of_the_cli_are_checked() {
    let (direct, lock) = example_graph();
    // Only tests need these.
    assert_none(&check_cli(
        &["mock", "runtime", "mio", "only-2"],
        &direct,
        &lock,
    ));
    let failures = check_cli(&["axum"], &direct, &lock);
    let path = "`axum` is not permitted (madrguard-cli -> client -> axum)";
    assert_one(&failures, &[path, "ADR 0020"]);
    let failures = check_cli(&["axmu"], &direct, &lock);
    assert_one(&failures, &["`axmu` does not exist", THIS_FILE]);
}
