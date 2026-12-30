//! Rule selectors and file glob matching.

use std::collections::{BTreeMap, BTreeSet};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use super::{Config, ConfigError, limits};
use crate::diagnostics::Severity;
use crate::rules::{REGISTRY, Rule};
use crate::source::RelPath;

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
            let glob = GlobBuilder::new(pattern.trim_start_matches("./"))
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

    #[test]
    fn edit_distance_basics() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
    }
}
