//! Rule selectors and file glob matching.

use std::collections::{BTreeMap, BTreeSet};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use super::{Config, ConfigError, limits};
use crate::diagnostics::Severity;
use crate::rules::{REGISTRY, Rule};
use crate::source::RelPath;

/// How deeply the braces of a glob may be nested.
///
/// `globset` translates and drops nested braces recursively, which overflows
/// the stack from about 1,600 levels (debug build, 1 MiB of stack). The locked
/// version also rejects more than 100 levels itself, but its message quotes the
/// whole glob.
const MAX_GLOB_NESTING: usize = 100;

/// How many characters of a glob that is nested too deeply are quoted.
const QUOTED_GLOB_CHARS: usize = 40;

/// Resolves the effective rule set and severities from a configuration.
///
/// Selectors are rule IDs (case-insensitive), ID prefixes such as `MG` or
/// `MG3`, or rule names. `select` enables, `ignore` then disables.
///
/// # Errors
///
/// Returns [`ConfigError::UnknownRule`] for selectors matching no rule.
pub fn resolve_rules(config: &Config) -> Result<Vec<(&'static Rule, Severity)>, ConfigError> {
    let mut enabled: BTreeMap<&'static str, &'static Rule> = BTreeMap::new();
    for selector in &config.lint.select {
        for rule in matching(selector, "lint.select")? {
            enabled.insert(rule.meta.id, rule);
        }
    }
    for selector in &config.lint.ignore {
        for rule in matching(selector, "lint.ignore")? {
            enabled.remove(rule.meta.id);
        }
    }
    let mut overrides = BTreeMap::new();
    for (key, severity) in &config.severity {
        let rule = crate::rules::find(key).ok_or_else(|| unknown(key, "severity"))?;
        overrides.insert(rule.meta.id, *severity);
    }
    Ok(enabled
        .into_values()
        .map(|rule| {
            let severity = overrides
                .get(rule.meta.id)
                .copied()
                .unwrap_or(rule.meta.default_severity);
            (rule, severity)
        })
        .collect())
}

/// An entry of `lint.select` without effect: `lint.ignore` disables every rule
/// that it matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelledSelector {
    /// Index of the entry in `lint.select`.
    pub select: usize,
    /// Indexes of the responsible entries in `lint.ignore`, ascending. An entry
    /// is left out if another one disables the same rules and more: with
    /// `ignore = ["MG113", "MG"]`, only `MG` is responsible.
    pub ignored_by: Vec<usize>,
}

/// Finds the entries of `lint.select` that `lint.ignore` cancels completely.
///
/// If [`resolve_rules`] returns no rule, these are all entries; `lint.select`
/// is empty if there are none.
///
/// # Errors
///
/// Returns [`ConfigError::UnknownRule`] for selectors matching no rule.
pub fn cancelled_selectors(config: &Config) -> Result<Vec<CancelledSelector>, ConfigError> {
    let ids = |selector: &String, key| -> Result<BTreeSet<&'static str>, ConfigError> {
        Ok(matching(selector, key)?.iter().map(|r| r.meta.id).collect())
    };
    let ignored = config
        .lint
        .ignore
        .iter()
        .map(|selector| ids(selector, "lint.ignore"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut cancelled = Vec::new();
    for (select, selector) in config.lint.select.iter().enumerate() {
        let selected = ids(selector, "lint.select")?;
        // What each entry of `lint.ignore` takes away from this selector.
        let removed: Vec<BTreeSet<_>> = ignored.iter().map(|ids| &selected & ids).collect();
        if !selected
            .iter()
            .all(|id| removed.iter().any(|ids| ids.contains(id)))
        {
            continue;
        }
        let covered = |ids| {
            removed
                .iter()
                .any(|other| other != ids && other.is_superset(ids))
        };
        cancelled.push(CancelledSelector {
            select,
            ignored_by: (0..removed.len())
                .filter(|&i| !removed[i].is_empty() && !covered(&removed[i]))
                .collect(),
        });
    }
    Ok(cancelled)
}

/// The rules that a selector matches, in registry order; none if it is unknown.
///
/// See [`resolve_rules`] for what a selector can be.
#[must_use]
pub fn matching_rules(selector: &str) -> Vec<&'static Rule> {
    let trimmed = selector.trim();
    let upper = trimmed.to_ascii_uppercase();
    REGISTRY
        .iter()
        .copied()
        .filter(|r| {
            r.meta.name == trimmed
                || (upper.starts_with("MG") && !upper.is_empty() && r.meta.id.starts_with(&upper))
        })
        .collect()
}

/// The name of the rule that an unknown selector probably means, if any.
#[must_use]
pub fn suggest_rule(selector: &str) -> Option<&'static str> {
    REGISTRY
        .iter()
        .map(|r| r.meta.name)
        .map(|name| (edit_distance(name, selector), name))
        .filter(|(d, _)| *d <= 3)
        .min()
        .map(|(_, name)| name)
}

fn matching(selector: &str, key: &str) -> Result<Vec<&'static Rule>, ConfigError> {
    let rules = matching_rules(selector);
    if rules.is_empty() {
        Err(unknown(selector, key))
    } else {
        Ok(rules)
    }
}

fn unknown(selector: &str, key: &str) -> ConfigError {
    ConfigError::UnknownRule {
        key: key.to_owned(),
        selector: selector.to_owned(),
        suggestion: suggest_rule(selector).map(str::to_owned),
    }
}

/// Levenshtein distance, used for suggestions.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Matches project-relative paths against glob patterns.
///
/// Patterns containing `/` match the whole project-relative path; patterns
/// without `/` match the file name. `*` does not cross `/`; use `**` for
/// any depth.
#[derive(Debug, Clone)]
pub struct FileMatcher {
    path_globs: GlobSet,
    name_globs: GlobSet,
    empty: bool,
    /// The configuration key and the length of all patterns.
    key: Box<str>,
    length: usize,
}

impl FileMatcher {
    /// Compiles patterns; `key` names the configuration key for errors.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidValue`] for invalid patterns.
    pub fn new(patterns: &[String], key: &str) -> Result<Self, ConfigError> {
        let mut paths = GlobSetBuilder::new();
        let mut names = GlobSetBuilder::new();
        for pattern in patterns {
            let text = pattern.trim_start_matches("./");
            if glob_nesting(text) > MAX_GLOB_NESTING {
                let start: String = pattern.chars().take(QUOTED_GLOB_CHARS).collect();
                return Err(ConfigError::InvalidValue {
                    key: key.to_owned(),
                    message: format!(
                        "invalid glob starting with `{start}`: \
                         braces are nested more than {MAX_GLOB_NESTING} levels deep"
                    ),
                });
            }
            let glob = GlobBuilder::new(text)
                .literal_separator(true)
                .backslash_escape(true)
                .build()
                .map_err(|e| ConfigError::InvalidValue {
                    key: key.to_owned(),
                    message: format!("invalid glob `{pattern}`: {e}"),
                })?;
            if pattern.contains('/') {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }
        let build = |b: GlobSetBuilder| {
            b.build().map_err(|e| ConfigError::InvalidValue {
                key: key.to_owned(),
                message: e.to_string(),
            })
        };
        Ok(Self {
            path_globs: build(paths)?,
            name_globs: build(names)?,
            empty: patterns.is_empty(),
            key: key.into(),
            length: patterns.iter().map(String::len).sum(),
        })
    }

    /// Whether no patterns were given.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// Whether `path` matches any pattern.
    #[must_use]
    pub fn matches(&self, path: &RelPath) -> bool {
        limits::admit_glob_match(&self.key, path.as_str(), self.length)
            && (self.path_globs.is_match(path.as_str())
                || path
                    .file_name()
                    .is_some_and(|name| self.name_globs.is_match(name)))
    }
}

/// How `globset` reads the next character of a glob.
#[derive(Clone, Copy)]
enum Reading {
    /// Outside of a class.
    Text,
    /// After a backslash.
    Escaped,
    /// After the `[` of a class, where `!` or `^` negates it.
    ClassStart,
    /// At the first character of a class, where `]` does not end it.
    ClassFirst,
    /// In a class, where braces and backslashes are ordinary characters.
    Class,
}

/// How deeply the braces of a glob are nested; never less than `globset`
/// nests them, on any system. The only exception are braces behind a class such
/// as `[[:digit:][]`, whose end is not recognized here; `globset` limits them.
///
/// A backslash behind `**` is ambiguous: `globset` takes it for a separator on
/// Windows, depending on what precedes, and for an escape otherwise. Both ways
/// to read the rest are followed here, with the greatest depth for each
/// [`Reading`]. The way that `globset` takes is always among them, and the result
/// is the same on every system. Nothing else in the nesting depends on the
/// system.
fn glob_nesting(glob: &str) -> usize {
    use Reading::{Class, ClassFirst, ClassStart, Escaped, Text};
    let mut depths = [None; 5];
    depths[Text as usize] = Some(0_usize);
    let (mut deepest, mut stars) = (0, 0);
    for c in glob.chars() {
        let mut next = [None; 5];
        let mut follow = |reading: Reading, depth: usize| {
            let known = &mut next[reading as usize];
            *known = (*known).max(Some(depth));
            deepest = deepest.max(depth);
        };
        for reading in [Text, Escaped, ClassStart, ClassFirst, Class] {
            let Some(depth) = depths[reading as usize] else {
                continue;
            };
            match (reading, c) {
                (Text, '\\') => {
                    follow(Escaped, depth);
                    if stars >= 2 {
                        follow(Text, depth);
                    }
                }
                (Text, '[') => follow(ClassStart, depth),
                (Text, '{') => follow(Text, depth + 1),
                (Text, '}') => follow(Text, depth.saturating_sub(1)),
                (Text | Escaped, _) | (Class, ']') => follow(Text, depth),
                (ClassStart, '!' | '^') => follow(ClassFirst, depth),
                (ClassStart | ClassFirst | Class, _) => follow(Class, depth),
            }
        }
        depths = next;
        stars = if c == '*' { stars + 1 } else { 0 };
    }
    deepest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(config: &Config) -> Vec<&'static str> {
        resolve_rules(config)
            .expect("valid")
            .into_iter()
            .map(|(r, _)| r.meta.id)
            .collect()
    }

    #[test]
    fn select_prefix_and_ignore() {
        let mut config = Config::default();
        config.lint.select = vec!["MG3".into()];
        config.lint.ignore = vec!["broken-external-link".into()];
        assert_eq!(ids(&config), vec!["MG301", "MG302", "MG303", "MG304"]);
    }

    /// The cancelled entries of `select` with the entries of `ignore`
    /// responsible for them.
    fn cancelled(select: &[&str], ignore: &[&str]) -> Vec<(usize, Vec<usize>)> {
        let mut config = Config::default();
        config.lint.select = select.iter().map(|s| (*s).to_owned()).collect();
        config.lint.ignore = ignore.iter().map(|s| (*s).to_owned()).collect();
        let cancelled = cancelled_selectors(&config).expect("valid");
        assert!(
            cancelled.len() == select.len() || !ids(&config).is_empty(),
            "no rule is active, but not all selectors are cancelled"
        );
        cancelled
            .into_iter()
            .map(|c| (c.select, c.ignored_by))
            .collect()
    }

    #[test]
    fn cancelled_selectors_name_the_responsible_ignores() {
        assert_eq!(cancelled(&["MG401"], &["MG401"]), [(0, vec![0])]);
        assert_eq!(cancelled(&["mg401"], &["list-marker"]), [(0, vec![0])]);
        // Each of them alone would suffice.
        assert_eq!(cancelled(&["MG401"], &["MG401", "MG4"]), [(0, vec![0, 1])]);
        // Unrelated and covered entries are not responsible.
        assert_eq!(cancelled(&["MG401"], &["MG1", "MG4"]), [(0, vec![1])]);
        assert_eq!(cancelled(&["MG"], &["MG113", "MG"]), [(0, vec![1])]);
        // Only together do they cancel the prefix.
        assert_eq!(cancelled(&["MG4"], &["MG401", "MG402"]), [(0, vec![0, 1])]);
        assert_eq!(
            cancelled(&["MG1", "MG401"], &["MG4", "MG1"]),
            [(0, vec![1]), (1, vec![0])]
        );
    }

    #[test]
    fn partly_ignored_selectors_are_not_cancelled() {
        assert_eq!(cancelled(&["MG"], &[]), []);
        assert_eq!(cancelled(&[], &["MG"]), []);
        assert_eq!(cancelled(&["MG1", "MG2"], &["MG113", "MG3"]), []);
        assert_eq!(cancelled(&["MG", "MG401"], &["MG401"]), [(1, vec![0])]);
    }

    #[test]
    fn severity_override_by_name() {
        let mut config = Config::default();
        config
            .severity
            .insert("missing-title".into(), Severity::Info);
        let resolved = resolve_rules(&config).expect("valid");
        let (_, severity) = resolved
            .iter()
            .find(|(r, _)| r.meta.id == "MG101")
            .expect("MG101");
        assert_eq!(*severity, Severity::Info);
    }

    #[test]
    fn lowercase_ids_are_accepted() {
        let mut config = Config::default();
        config.lint.select = vec!["mg101".into()];
        assert_eq!(ids(&config), vec!["MG101"]);
    }

    #[test]
    fn matching_rules_follow_the_selector_language() {
        let ids = |selector| -> Vec<&str> {
            let rules = matching_rules(selector);
            rules.iter().map(|r| r.meta.id).collect()
        };
        let mg3 = ["MG301", "MG302", "MG303", "MG304", "MG305"];
        assert_eq!(ids("MG3"), mg3);
        assert_eq!(ids(" mg3 "), mg3);
        assert_eq!(ids("MG101"), ["MG101"]);
        assert_eq!(ids("missing-title"), ["MG101"]);
        assert_eq!(matching_rules("MG").len(), REGISTRY.len());
        for unknown in [
            "",
            " ",
            "M",
            "3",
            "MG999",
            "MG1011",
            "missing",
            "Missing-Title",
        ] {
            assert!(ids(unknown).is_empty(), "{unknown:?}");
        }
    }

    #[test]
    fn suggestions_are_names_of_rules() {
        assert_eq!(suggest_rule("missing-titel"), Some("missing-title"));
        assert_eq!(suggest_rule("Missing-Title"), Some("missing-title"));
        for unknown in ["", "MG", "MG999", "nonsense-word"] {
            assert_eq!(suggest_rule(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn file_matcher_semantics() {
        let m = FileMatcher::new(&["docs/adr/**/*.md".into(), "template.md".into()], "k")
            .expect("valid");
        let p = |s: &str| RelPath::new(s).expect("path");
        assert!(m.matches(&p("docs/adr/0001-x.md")));
        assert!(m.matches(&p("docs/adr/sub/0001-x.md")));
        assert!(m.matches(&p("elsewhere/template.md")));
        assert!(!m.matches(&p("docs/other/0001-x.md")));
        let star = FileMatcher::new(&["docs/*.md".into()], "k").expect("valid");
        assert!(!star.matches(&p("docs/adr/x.md")));
    }

    /// `depth` braces around `inner`.
    fn nested(depth: usize, inner: &str) -> String {
        format!("{}{inner}{}", "{".repeat(depth), "}".repeat(depth))
    }

    #[test]
    fn classes_in_globs_never_match_a_separator() {
        let matches = |glob: &str, path: &str| {
            FileMatcher::new(&[glob.into()], "k")
                .expect("valid")
                .matches(&RelPath::new(path).expect("valid"))
        };
        // With a separator elsewhere, the glob is compared with the whole path.
        for (glob, other) in [
            ("docs/adr[!a]0001-x.md", "docs/adr-0001-x.md"),
            ("docs/adr[/-]0001-x.md", "docs/adr-0001-x.md"),
            ("docs/adr[+-9]0001-x.md", "docs/adr50001-x.md"),
        ] {
            assert!(!matches(glob, "docs/adr/0001-x.md"), "{glob}");
            assert!(matches(glob, other), "{glob}");
        }
        assert!(matches("adr/[[:digit:]]/x.md", "adr/7/x.md"));
        assert!(!matches("adr/[[:digit:]]/x.md", "adr/a/x.md"));
    }

    #[test]
    fn deeply_nested_globs_are_rejected() {
        let max = MAX_GLOB_NESTING;
        for accepted in [
            nested(max, "a"),
            nested(max, ""),
            format!("{}b{}", "{a,".repeat(max), "}".repeat(max)),
            // Braces that are not nested, or that are ordinary characters.
            "{a,{b,c}}".repeat(1000),
            "\\{".repeat(1000),
            format!("[{}]", "{".repeat(1000)),
            format!("[]{}]", "{".repeat(1000)),
            format!("[!]{}]", "{".repeat(1000)),
            r"docs/**/\{x\}.md".repeat(1000),
        ] {
            let result = FileMatcher::new(std::slice::from_ref(&accepted), "k");
            assert!(result.is_ok(), "{accepted}: {result:?}");
        }
        for rejected in [
            nested(max + 1, "a"),
            nested(30_000, "a"),
            nested(30_000, ""),
            // Invalid for another reason, found after the nested braces.
            nested(30_000, "a") + "}",
            nested(30_000, "a") + "[",
            // The backslash does not escape the end of the class.
            format!("[\\]{}", nested(30_000, "a")),
            format!("./{}", nested(30_000, "ä/")),
            // On Windows, the backslash behind `**` is a separator.
            format!("{}a{}", r"**\{".repeat(5000), "}".repeat(5000)),
        ] {
            let error = FileMatcher::new(&["*.md".into(), rejected], "k").expect_err("too deep");
            let error = error.to_string();
            assert!(
                error.starts_with("invalid value for `k`: invalid glob starting with `"),
                "{error}"
            );
            assert!(error.ends_with("more than 100 levels deep"), "{error}");
            assert!(error.len() < 200, "{error}");
        }
    }

    /// The nesting of the groups in the expression that `globset` generates.
    /// Literal parentheses are escaped in it; the groups for `**` do not count.
    fn group_nesting(regex: &str) -> usize {
        let regex = regex
            .strip_prefix("(?-u)")
            .expect("flags")
            .replace("(?:/?|.*/)", "")
            .replace("(?:/|/.*/)", "");
        let (mut depth, mut deepest) = (0, 0);
        let mut chars = regex.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '(' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        deepest
    }

    #[test]
    fn glob_nesting_agrees_with_globset() {
        // All globs of up to five of these characters, alone and in front of
        // more braces, which reveal a class that ends elsewhere; also behind `[`,
        // and behind `**\`, which systems read differently.
        const CHARS: &[u8] = b"{}[]\\!,*/";
        let (mut nested, mut ambiguous) = (0, 0);
        for length in 0..=5 {
            for number in 0..CHARS.len().pow(length) {
                let mut rest = number;
                let mut glob = String::new();
                for _ in 0..length {
                    glob.push(char::from(CHARS[rest % CHARS.len()]));
                    rest /= CHARS.len();
                }
                let braces = format!("{glob}{{{{{{}}}}}}");
                for glob in [format!(r"**\{braces}"), format!("[{braces}"), braces, glob] {
                    let parsed = GlobBuilder::new(&glob)
                        .literal_separator(true)
                        .backslash_escape(true)
                        // Keeps groups without content in the expression.
                        .empty_alternates(true)
                        .build();
                    let Ok(parsed) = parsed else { continue };
                    let (counted, actual) = (glob_nesting(&glob), group_nesting(parsed.regex()));
                    if glob.contains(r"**\") {
                        assert!(counted >= actual, "{glob}: {counted} < {actual}");
                        ambiguous += 1;
                    } else {
                        assert_eq!(counted, actual, "{glob}");
                        nested += usize::from(actual > 1);
                    }
                }
            }
        }
        assert!(nested > 1000 && ambiguous > 1000, "{nested}, {ambiguous}");
    }

    #[test]
    fn edit_distance_basics() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
    }
}
