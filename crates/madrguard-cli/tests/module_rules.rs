//! Checks the dependencies between the modules of `madrguard-core` against the
//! rules below, and that `docs/architecture.md` shows the same rules (ADR 0021).
//!
//! The test reads the source as tokens, without expanding or type checking it.
//! Every path in production code counts, wherever it is written. A form that the
//! test cannot follow fails instead of being ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

struct Rules {
    /// Modules that depend on these other modules and on no others.
    only: &'static [(&'static str, &'static [&'static str])],
    /// Modules whose submodules do not depend on each other.
    separate: &'static [&'static str],
    /// The permitted cycles, each from its alphabetically first module.
    cycles: &'static [&'static [&'static str]],
}

const RULES: Rules = Rules {
    only: &[
        ("date", &[]),
        ("diagnostics", &["source"]),
        ("source", &[]),
        ("text", &[]),
    ],
    separate: &["rules"],
    cycles: &[
        &["config", "rules"],
        &["formats", "links"],
        &["formats", "links", "model"],
        &["formats", "model"],
    ],
};

const THIS_FILE: &str = "crates/madrguard-cli/tests/module_rules.rs";
const DOCUMENT: &str = "docs/architecture.md";
const SOURCE: &str = "crates/madrguard-core/src";

/// The names of a module and its parents; empty for `lib.rs`.
type Module = Vec<String>;
/// The text of each file, by its path below `src`.
type Files = BTreeMap<String, String>;
/// File, line and the path as written, for example `crate::source::Span`.
type Place = (String, usize, String);
/// From, to: the places that cause the dependency. Between two top-level modules,
/// or between two submodules of the same one.
type Dependencies = BTreeMap<(Module, Module), BTreeSet<Place>>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_files(directory: &Path, prefix: &str, files: &mut Files) {
    for entry in fs::read_dir(directory).expect("directory") {
        let path = entry.expect("entry").path();
        let name = path.file_name().expect("name").to_string_lossy();
        let name = format!("{prefix}{name}");
        if path.is_dir() {
            read_files(&path, &format!("{name}/"), files);
        } else {
            files.insert(name, fs::read_to_string(&path).expect("text"));
        }
    }
}

// Reading the source

/// The modules of a crate, without test code.
struct Source<'a> {
    files: &'a Files,
    /// The names that `use` declares in each module, with their paths.
    names: BTreeMap<Module, Vec<(String, Vec<String>)>>,
    /// The paths written in each module.
    references: Vec<(Module, Vec<String>, Place)>,
    failures: Vec<String>,
}

fn ident(tokens: &[TokenTree], index: usize) -> Option<String> {
    match tokens.get(index) {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

fn is(tokens: &[TokenTree], index: usize, char: char) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Punct(punct)) if punct.as_char() == char)
}

/// Whether there is a `::`.
fn is_separator(tokens: &[TokenTree], index: usize) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Punct(p)) if p.spacing() == Spacing::Joint)
        && is(tokens, index, ':')
        && is(tokens, index + 1, ':')
}

fn group(tokens: &[TokenTree], index: usize, delimiter: Delimiter) -> Option<TokenStream> {
    match tokens.get(index) {
        Some(TokenTree::Group(group)) if group.delimiter() == delimiter => Some(group.stream()),
        _ => None,
    }
}

/// The names of a path from `index` on, and the index after it.
fn path(tokens: &[TokenTree], mut index: usize) -> (Vec<String>, usize) {
    let mut path = Vec::new();
    while let Some(name) = ident(tokens, index) {
        path.push(name);
        index += 1;
        if !is_separator(tokens, index) || ident(tokens, index + 2).is_none() {
            break;
        }
        index += 2;
    }
    (path, index)
}

/// The index after the item that starts at `index`; `None` for a field, a match
/// arm or anything else that is not an item.
fn end_of_item(tokens: &[TokenTree], mut index: usize) -> Option<usize> {
    while is(tokens, index, '#') {
        index += 2;
    }
    if ident(tokens, index).as_deref() == Some("pub") {
        index += 1;
        index += usize::from(group(tokens, index, Delimiter::Parenthesis).is_some());
    }
    let has_block = match ident(tokens, index)?.as_str() {
        "enum" | "fn" | "impl" | "mod" | "struct" | "trait" => true,
        "const" => ident(tokens, index + 1).as_deref() == Some("fn"),
        "static" | "type" | "use" => false,
        _ => return None,
    };
    let is_end = |index: &usize| {
        is(tokens, *index, ';') || has_block && group(tokens, *index, Delimiter::Brace).is_some()
    };
    (index..tokens.len()).find(is_end).map(|end| end + 1)
}

impl<'a> Source<'a> {
    fn new(files: &'a Files) -> Self {
        let mut source = Source {
            files,
            names: BTreeMap::new(),
            references: Vec::new(),
            failures: Vec::new(),
        };
        source.read_file(&Vec::new(), "lib.rs");
        source
    }

    fn read_file(&mut self, module: &Module, file: &str) {
        match self.files[file].parse() {
            Ok(tokens) => self.read_module(module, file, tokens),
            Err(error) => self.failures.push(format!("{SOURCE}/{file}: {error}")),
        }
    }

    fn read_module(&mut self, module: &Module, file: &str, tokens: TokenStream) {
        self.names.entry(module.clone()).or_default();
        self.read(module, file, tokens, false);
    }

    fn unsupported(&mut self, file: &str, token: &TokenTree, form: &str) {
        self.failures.push(format!(
            "{SOURCE}/{file}:{}: {form} is not supported, because {THIS_FILE} cannot follow it; \
             write the code without it",
            token.span().start().line
        ));
    }

    fn read(&mut self, module: &Module, file: &str, tokens: TokenStream, in_attribute: bool) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        let mut index = 0;
        while let Some(token) = tokens.get(index) {
            match token {
                TokenTree::Group(group) => {
                    self.read(module, file, group.stream(), in_attribute);
                    index += 1;
                }
                // For example `#[serde(with = "crate::date")]`
                TokenTree::Literal(literal) => {
                    let text = literal.to_string();
                    let text = text.trim_matches(['r', '#', '"']);
                    if in_attribute && let Ok(tokens) = text.parse::<TokenStream>() {
                        let (path, _) = path(&tokens.into_iter().collect::<Vec<_>>(), 0);
                        if path.len() > 1 {
                            self.add(module, file, token, path);
                        }
                    }
                    index += 1;
                }
                // A lifetime
                TokenTree::Punct(punct) if punct.as_char() == '\'' => index += 2,
                TokenTree::Punct(punct) if punct.as_char() == '#' => {
                    index += 1 + usize::from(is(&tokens, index + 1, '!'));
                    if let Some(attribute) = group(&tokens, index, Delimiter::Bracket) {
                        index += 1;
                        index = self.read_attribute(module, file, attribute, &tokens, index);
                    }
                }
                // The rest of `<T as Trait>::name`, or a path to another crate
                TokenTree::Punct(_) if is_separator(&tokens, index) => {
                    index = path(&tokens, index + 2).1;
                }
                TokenTree::Punct(_) => index += 1,
                TokenTree::Ident(_) => {
                    index = self.read_name(module, file, &tokens, index, in_attribute);
                }
            }
        }
    }

    /// Returns the index after the attribute, or after the test code that it marks.
    fn read_attribute(
        &mut self,
        module: &Module,
        file: &str,
        attribute: TokenStream,
        tokens: &[TokenTree],
        index: usize,
    ) -> usize {
        match attribute.to_string().replace(' ', "").as_str() {
            "test" | "cfg(test)" => {
                if let Some(end) = end_of_item(tokens, index) {
                    return end;
                }
                let form = "`#[cfg(test)]` on anything but an item";
                self.unsupported(file, &tokens[index - 1], form);
            }
            text if text.starts_with("doc=") => {}
            _ => self.read(module, file, attribute, true),
        }
        index
    }

    /// Reads what a name begins: a module, an import or a path.
    fn read_name(
        &mut self,
        module: &Module,
        file: &str,
        tokens: &[TokenTree],
        index: usize,
        in_attribute: bool,
    ) -> usize {
        let name = ident(tokens, index).expect("name");
        let next = ident(tokens, index + 1);
        match (name.as_str(), next) {
            ("mod", Some(name)) => {
                let child: Module = module.iter().cloned().chain([name]).collect();
                if let Some(content) = group(tokens, index + 2, Delimiter::Brace) {
                    self.read_module(&child, file, content);
                } else {
                    let path = child.join("/");
                    let files = [format!("{path}.rs"), format!("{path}/mod.rs")];
                    match files.iter().find(|file| self.files.contains_key(*file)) {
                        Some(file) => self.read_file(&child, file),
                        None => self.unsupported(file, &tokens[index], "a module without file"),
                    }
                }
                return index + 3;
            }
            ("use", _) if !is(tokens, index + 1, '<') => {
                let end = (index..tokens.len()).find(|index| is(tokens, *index, ';'));
                let end = end.unwrap_or(tokens.len());
                self.read_import(module, file, &tokens[index + 1..end], &[]);
                return end;
            }
            ("extern", Some(next)) if next == "crate" => {
                self.unsupported(file, &tokens[index], "`extern crate`");
            }
            ("include" | "macro_rules", _) if is(tokens, index + 1, '!') => {
                self.unsupported(file, &tokens[index], &format!("`{name}!`"));
            }
            ("path", _) if in_attribute && is(tokens, index + 1, '=') => {
                self.unsupported(file, &tokens[index], "`#[path]`");
            }
            _ => {}
        }
        let (path, end) = path(tokens, index);
        // A single name is no path: it is local or was imported.
        if path.len() > 1 {
            self.add(module, file, &tokens[index], path);
        }
        end
    }

    /// Reads the part of an import that follows `prefix`, also in groups.
    fn read_import(
        &mut self,
        module: &Module,
        file: &str,
        tokens: &[TokenTree],
        prefix: &[String],
    ) {
        for tokens in tokens.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ',')) {
            let Some(first) = tokens.first() else {
                continue;
            };
            if is_separator(tokens, 0) {
                continue; // A path to another crate
            }
            let (names, end) = path(tokens, 0);
            let mut full: Vec<_> = prefix.iter().cloned().chain(names).collect();
            let rest = if is_separator(tokens, end) {
                end + 2
            } else {
                end
            };
            if let Some(content) = group(tokens, rest, Delimiter::Brace) {
                let content: Vec<_> = content.into_iter().collect();
                self.read_import(module, file, &content, &full);
                continue;
            }
            if is(tokens, rest, '*') {
                self.unsupported(file, first, "a glob import");
                continue;
            }
            if full.len() > 1 && full.last().is_some_and(|name| name == "self") {
                full.pop();
            }
            let renamed = (ident(tokens, end).as_deref() == Some("as")).then_some(end + 1);
            let name = renamed.and_then(|index| ident(tokens, index));
            let name = name.or(full.last().cloned()).expect("name");
            let names = self.names.get_mut(module).expect("module");
            names.push((name, full.clone()));
            self.add(module, file, first, full);
        }
    }

    fn add(&mut self, module: &Module, file: &str, token: &TokenTree, path: Vec<String>) {
        let line = token.span().start().line;
        let place = (file.to_owned(), line, path.join("::"));
        self.references.push((module.clone(), path, place));
    }

    /// Finds the modules that a path in the module `from` leads to: the one that
    /// it names, and through `use` the one that defines the item. Follows every
    /// import only once, so it ends for imports that refer to each other. Returns
    /// whether a path from the root of the crate names something there.
    fn resolve(
        &self,
        from: &Module,
        path: &[String],
        followed: &mut BTreeSet<(Module, Vec<String>)>,
        found: &mut BTreeSet<Module>,
    ) -> bool {
        let mut at = from.clone();
        let mut path = path;
        let mut is_local = false;
        while let Some(first) = path.first() {
            match first.as_str() {
                "crate" => at.clear(),
                "self" => {}
                "super" => drop(at.pop()),
                _ => break,
            }
            is_local = true;
            path = &path[1..];
        }
        let mut is_known = true;
        while let Some((name, rest)) = path.split_first() {
            at.push(name.clone());
            if self.names.contains_key(&at) {
                is_local = true;
                path = rest;
                continue;
            }
            at.pop();
            let imports = self.names[&at].iter().filter(|(import, _)| import == name);
            let imports: Vec<_> = imports.collect();
            is_known = !(is_local && at.is_empty() && imports.is_empty());
            for (_, target) in imports {
                if followed.insert((at.clone(), target.clone())) {
                    let target = [target, rest].concat();
                    is_known &= self.resolve(&at, &target, followed, found);
                }
            }
            break;
        }
        if is_local && !at.is_empty() {
            found.insert(at);
        }
        is_known
    }

    fn dependencies(&mut self) -> Dependencies {
        let mut dependencies = Dependencies::new();
        for (from, path, place) in &self.references {
            let mut found = BTreeSet::new();
            if !self.resolve(from, path, &mut BTreeSet::new(), &mut found) {
                self.failures.push(format!(
                    "{}: lib.rs has no such module or re-export; {THIS_FILE} cannot follow \
                     items that lib.rs itself defines, so move them into a module",
                    show_place(place)
                ));
            }
            for to in found.iter().filter(|_| !from.is_empty()) {
                let depth = if from[0] == to[0] { 2 } else { 1 };
                if let (Some(from), Some(to)) = (from.get(..depth), to.get(..depth))
                    && from != to
                {
                    let places = dependencies.entry((from.to_vec(), to.to_vec()));
                    places.or_default().insert(place.clone());
                }
            }
        }
        dependencies
    }
}

// Comparison with the rules

/// For each module the modules it depends on, each with one place.
type Graph<'a> = BTreeMap<&'a str, BTreeMap<&'a str, &'a Place>>;

/// Adds every cycle that begins with `path` and has its first module as the
/// alphabetically first one.
fn find_cycles<'a>(graph: &Graph<'a>, path: &mut Vec<&'a str>, cycles: &mut Vec<Vec<&'a str>>) {
    let next = graph.get(path[path.len() - 1]);
    for module in next.into_iter().flat_map(|next| next.keys()) {
        if *module == path[0] {
            cycles.push(path.clone());
        } else if *module > path[0] && !path.contains(module) {
            path.push(module);
            find_cycles(graph, path, cycles);
            path.pop();
        }
    }
}

fn check(rules: &Rules, files: &Files) -> Vec<String> {
    let mut source = Source::new(files);
    let dependencies = source.dependencies();
    let Source {
        names,
        mut failures,
        ..
    } = source;

    let mut graph = Graph::new();
    for ((from, to), places) in &dependencies {
        let list = || places.iter().map(show_place).collect::<Vec<_>>().join(", ");
        if from.len() == 1 {
            let place = places.first().expect("place");
            graph.entry(&from[0]).or_default().insert(&to[0], place);
            for (_, only) in rules.only.iter().filter(|(module, _)| *module == from[0]) {
                if !only.contains(&to[0].as_str()) {
                    let only = match only {
                        [] => "no other module".to_owned(),
                        _ => format!("only `{}`", only.join("`, `")),
                    };
                    failures.push(format!(
                        "`{}` must not depend on `{}`, it may depend on {only} (ADR 0021): {}; \
                         remove these paths or move the code",
                        from[0],
                        to[0],
                        list()
                    ));
                }
            }
        } else if rules.separate.contains(&from[0].as_str()) {
            failures.push(format!(
                "`{}` must not depend on `{}`, because the submodules of `{}` are separate (ADR \
                 0021): {}; move what both need out of them",
                from.join("::"),
                to.join("::"),
                from[0],
                list()
            ));
        }
    }

    for (module, only) in rules.only {
        for name in [module].into_iter().chain(*only) {
            if !names.contains_key(&vec![(*name).to_owned()]) {
                failures.push(format!(
                    "`{name}` is no module of madrguard-core, so its rule has no effect; correct \
                     or remove it in RULES in {THIS_FILE} and in {DOCUMENT}"
                ));
            } else if name != module && !graph.get(module).is_some_and(|to| to.contains_key(name)) {
                failures.push(format!(
                    "`{module}` may depend on `{name}`, but does not; remove the permission in \
                     RULES in {THIS_FILE} and in {DOCUMENT}"
                ));
            }
        }
    }
    for module in rules.separate {
        let is_submodule = |path: &&Module| path.len() == 2 && path[0] == *module;
        if names.keys().filter(is_submodule).count() < 2 {
            failures.push(format!(
                "`{module}` has no submodules to keep separate, so its rule has no effect; \
                 correct or remove it in RULES in {THIS_FILE} and in {DOCUMENT}"
            ));
        }
    }

    let mut cycles = Vec::new();
    for module in graph.keys() {
        find_cycles(&graph, &mut vec![module], &mut cycles);
    }
    for cycle in rules.cycles {
        if !cycles.iter().any(|found| found == cycle) {
            failures.push(format!(
                "the permitted cycle {} does not exist; remove it in RULES in {THIS_FILE} and in \
                 {DOCUMENT}",
                show_cycle(cycle)
            ));
        }
    }
    cycles.retain(|cycle| !rules.cycles.contains(&cycle.as_slice()));
    cycles.sort_by_key(Vec::len);
    // One dependency can close many cycles; the shortest ones show it best.
    for cycle in cycles.iter().take(3) {
        let next = cycle.iter().cycle().skip(1);
        let steps = cycle
            .iter()
            .zip(next)
            .map(|(from, to)| show_place(graph[from][to]));
        failures.push(format!(
            "new cycle {} (one of {}, ADR 0021): {}; remove one of these dependencies",
            show_cycle(cycle),
            cycles.len(),
            steps.collect::<Vec<_>>().join(", ")
        ));
    }
    failures
}

fn show_place((file, line, path): &Place) -> String {
    format!("{SOURCE}/{file}:{line} `{path}`")
}

/// A cycle as in the documentation, for example `` `config` → `rules` → `config` ``.
fn show_cycle(cycle: &[&str]) -> String {
    let modules = cycle.iter().chain(cycle.first());
    let modules: Vec<_> = modules.map(|module| format!("`{module}`")).collect();
    modules.join(" → ")
}

/// Compares the section "Module rules" with the rules, in both directions.
fn check_documented(rules: &Rules, document: &str) -> Vec<String> {
    let only = rules.only.iter().map(|(module, only)| {
        let only: Vec<_> = only.iter().map(|name| format!("`{name}`")).collect();
        let only = if only.is_empty() {
            "–".to_owned()
        } else {
            only.join(", ")
        };
        format!("| `{module}` | {only} |")
    });
    let separate = rules.separate.iter();
    let separate =
        separate.map(|module| format!("| Submodules of `{module}` | not on each other |"));
    let cycles = rules
        .cycles
        .iter()
        .map(|cycle| format!("| {} |", show_cycle(cycle)));
    let expected: BTreeSet<_> = only.chain(separate).chain(cycles).collect();

    // Rows, without the heads and without the reasons for the cycles
    let section = document
        .lines()
        .skip_while(|line| *line != "### Module rules");
    let section = section.skip(1).take_while(|line| !line.starts_with('#'));
    let rows = section.filter(|line| line.starts_with("| ") && line.contains('`'));
    let rows = rows.map(|row| match row.split_once(" | ") {
        Some((cycle, _)) if cycle.contains('→') => format!("{cycle} |"),
        _ => row.to_owned(),
    });
    let documented: BTreeSet<_> = rows.collect();
    let differences = expected.symmetric_difference(&documented).map(|row| {
        let (place, other) = if documented.contains(row) {
            (DOCUMENT, "RULES")
        } else {
            ("RULES", DOCUMENT)
        };
        format!("only {place} contains the rule `{row}`, {other} does not; RULES in {THIS_FILE} is authoritative")
    });
    differences.collect()
}

fn assert_none(failures: &[String]) {
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[test]
fn core_follows_the_rules() {
    let mut files = Files::new();
    read_files(&root().join(SOURCE), "", &mut files);
    assert_none(&check(&RULES, &files));
}

#[test]
fn documentation_shows_the_rules() {
    let document = fs::read_to_string(root().join(DOCUMENT)).expect(DOCUMENT);
    assert_none(&check_documented(&RULES, &document));
}

// Tests of the comparisons with constructed sources

const EXAMPLE_RULES: Rules = Rules {
    only: &[("diagnostics", &["source"]), ("source", &[])],
    separate: &["rules"],
    cycles: &[&["config", "rules"]],
};

/// A crate that follows the rules, with `text` as the content of one more file or
/// at the end of an existing one, from line 2 on.
fn example(file: &str, text: &str) -> Files {
    let mut files: Files = [
        (
            "lib.rs",
            "pub mod config; pub mod diagnostics; pub mod engine; pub mod rules; pub mod source; \
             pub use config::{Config, Level as Severity};",
        ),
        ("config.rs", "use crate::rules::Rule;"),
        ("diagnostics.rs", "use crate::source::Span;"),
        ("engine/mod.rs", "use crate::{config::Config, rules::Rule};"),
        (
            "rules/mod.rs",
            "mod links; mod style; pub use links::Link; use crate::config::Config;",
        ),
        ("rules/links.rs", "use super::Rule;"),
        ("rules/style.rs", "use crate::rules::Rule;"),
        ("source.rs", "pub struct Span;"),
    ]
    .map(|(file, text)| (file.to_owned(), text.to_owned()))
    .into();
    let content = files.entry(file.to_owned()).or_default();
    *content = format!("{content}\n{text}");
    files
}

/// Requires exactly one failure, which contains all of these texts.
fn assert_one(failures: &[String], texts: &[&str]) {
    assert_eq!(failures.len(), 1, "{texts:?}: {failures:#?}");
    for text in texts {
        assert!(
            failures[0].contains(text),
            "no `{text}` in: {}",
            failures[0]
        );
    }
}

#[test]
fn forbidden_dependencies_fail() {
    for (file, text, message, place) in [
        (
            "source.rs",
            "use crate::config::Config;",
            "`source` must not depend on `config`, it may depend on no other module",
            "source.rs:2 `crate::config::Config`",
        ),
        (
            "diagnostics.rs",
            "\nuse crate::config::Config;",
            "`diagnostics` must not depend on `config`, it may depend on only `source`",
            "diagnostics.rs:3 `crate::config::Config`",
        ),
        (
            "rules/style.rs",
            "use super::links::Url;",
            "`rules::style` must not depend on `rules::links`",
            "rules/style.rs:2 `super::links::Url`",
        ),
        // `rules` re-exports it
        (
            "rules/style.rs",
            "use super::Link;",
            "`rules::style` must not depend on `rules::links`",
            "rules/style.rs:2 `super::Link`",
        ),
    ] {
        let failures = check(&EXAMPLE_RULES, &example(file, text));
        assert_one(&failures, &[message, place, "ADR 0021"]);
    }
}

#[test]
fn new_cycles_fail() {
    let files = example("rules/links.rs", "use crate::engine::Linter;");
    let failures = check(&EXAMPLE_RULES, &files);
    // engine → rules, and engine → config → rules
    assert_eq!(failures.len(), 2, "{failures:#?}");
    let place = "rules/links.rs:2 `crate::engine::Linter`";
    assert_one(&failures[..1], &["`engine` → `rules` → `engine`", place]);
    let cycle = "`config` → `rules` → `engine` → `config`";
    assert_one(&failures[1..], &[cycle, place, "engine/mod.rs:1"]);
}

#[test]
fn every_form_of_a_path_counts() {
    for text in [
        "use crate::{\nengine::{self}, config::{Config, Level}};",
        "\nuse crate::config as renamed;",
        "use crate as root;\nfn f(_: root::config::Config) {}",
        "\nuse crate::Config;",
        "\nfn f() -> crate::Severity {}",
        "\npub use super::config::Config;",
        "\nfn f(_: &'static crate::config::Config, _: Span) {}",
        "\nfn f(_: *const crate::config::Config) {}",
        "\nfn f<T: Iterator>(_: <Vec<crate::config::Config> as IntoIterator>::Item) {}",
        "\nfn f() { println!(\"{}\", crate::config::NAME); }",
        "\nfn f() { custom!(a => [crate::config::NAME]); }",
        "\n#[derive(crate::config::Derive)] struct S;",
        "\n#[serde(with = \"crate::config::text\")] struct S;",
        "mod inner {\nuse super::super::config::Config; }",
        "\n#[cfg(any(test, feature = \"x\"))] use crate::config::Config;",
        "#[cfg(test)] mod tests { use crate::rules::Rule; }\nuse crate::config::Config;",
        "#[cfg(test)] use crate::rules::{Rule};\nuse crate::config::Config;",
    ] {
        let failures = check(&EXAMPLE_RULES, &example("source.rs", text));
        let failures: Vec<_> = failures
            .into_iter()
            .filter(|failure| !failure.contains("on `engine`"))
            .collect();
        let texts = [
            "`source` must not depend on `config`",
            "crates/madrguard-core/src/source.rs:3 `",
        ];
        assert_one(&failures, &texts);
    }
}

#[test]
fn what_is_no_dependency_passes() {
    for text in [
        "",
        "/// [`Config`](crate::config::Config)\n// crate::config::Config\nstruct S;",
        "const TEXT: &str = \"use crate::config::Config;\";",
        "#[cfg(test)]\nmod tests {\nuse crate::config::*;\nmacro_rules! m { () => {} }\n}",
        "#[cfg(test)]\npub(crate) mod testing;",
        "#[test]\nfn t() { crate::config::f(); }",
        "#[cfg(test)]\nuse crate::config::{Config};",
        "mod config { pub struct Own; }\nfn f(_: config::Own) {}",
        "use ::config::Other;\nfn f(_: ::config::Other) {}",
        // Imports that refer to each other
        "use self::a as b;\nuse self::b as a;\nfn f(_: a::b::a) {}",
    ] {
        assert_none(&check(&EXAMPLE_RULES, &example("source.rs", text)));
    }
}

#[test]
fn what_the_test_cannot_follow_fails() {
    for (text, message) in [
        ("use crate::config::*;", "a glob import"),
        ("use crate::{config::{*}};", "a glob import"),
        ("macro_rules! m { () => {} }", "`macro_rules!`"),
        ("include!(\"other.rs\");", "`include!`"),
        ("extern crate self as own;", "`extern crate`"),
        ("#[path = \"other.rs\"] mod inner {}", "`#[path]`"),
        ("mod missing;", "a module without file"),
        ("struct S { #[cfg(test)] field: u8 }", "`#[cfg(test)]` on"),
        ("fn f() { crate::unknown(); }", "lib.rs has no such module"),
        ("fn f() { \"", "source.rs"),
    ] {
        let failures = check(&EXAMPLE_RULES, &example("source.rs", text));
        let place = "crates/madrguard-core/src/source.rs";
        if text.ends_with('"') {
            // Without the file, the permitted dependency on it is missing, too.
            assert!(failures[0].contains(place), "{failures:#?}");
        } else {
            assert_one(&failures, &[message, &format!("{place}:2")]);
        }
    }
}

#[test]
fn rules_without_effect_fail() {
    let check = |rules: Rules| check(&rules, &example("source.rs", ""));
    let unknown = check(Rules {
        only: &[("sorce", &[])],
        ..EXAMPLE_RULES
    });
    assert_one(&unknown, &["`sorce` is no module", THIS_FILE]);
    let unused = check(Rules {
        only: &[("diagnostics", &["source", "engine"])],
        ..EXAMPLE_RULES
    });
    let texts = ["`diagnostics` may depend on `engine`, but does not"];
    assert_one(&unused, &texts);
    let separate = check(Rules {
        separate: &["rules", "source"],
        ..EXAMPLE_RULES
    });
    assert_one(&separate, &["`source` has no submodules"]);
    let cycle = check(Rules {
        cycles: &[&["config", "rules"], &["engine", "rules"]],
        ..EXAMPLE_RULES
    });
    assert_one(&cycle, &["cycle `engine` → `rules` → `engine` does not"]);
}

#[test]
fn differences_to_the_documentation_fail() {
    let document = "### Module rules\n\n| Module | Depends only on |\n|---|---|\n\
                    | `diagnostics` | `source` |\n| `source` | – |\n\
                    | Submodules of `rules` | not on each other |\n\n\
                    | Permitted cycle | Reason |\n|---|---|\n\
                    | `config` → `rules` → `config` | `Rule` |\n\n## Next\n\n| `x` | y |";
    assert_none(&check_documented(&EXAMPLE_RULES, document));
    let check = |from, to| check_documented(&EXAMPLE_RULES, &document.replace(from, to));
    let removed = check("| `source` | – |\n", "");
    assert_one(&removed, &["only RULES contains", "`source` | –", DOCUMENT]);
    let added = check("## Next", "| `engine` | – |\n\n## Next");
    let texts = ["only docs/architecture.md contains", "`engine`", THIS_FILE];
    assert_one(&added, &texts);
    let changed = check("`diagnostics` | `source`", "`diagnostics` | `config`");
    assert_eq!(changed.len(), 2, "{changed:#?}");
    let cycle = check("→ `config` |", "→ `engine` |");
    assert_eq!(cycle.len(), 2, "{cycle:#?}");
}
