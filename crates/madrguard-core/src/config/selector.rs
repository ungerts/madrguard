//! Rule selectors and file glob matching.

use std::collections::BTreeMap;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use super::{Config, ConfigError};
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

fn matching(selector: &str, key: &str) -> Result<Vec<&'static Rule>, ConfigError> {
    let trimmed = selector.trim();
    let upper = trimmed.to_ascii_uppercase();
    let rules: Vec<&'static Rule> = REGISTRY
        .iter()
        .copied()
        .filter(|r| {
            r.meta.name == trimmed
                || (upper.starts_with("MG") && !upper.is_empty() && r.meta.id.starts_with(&upper))
        })
        .collect();
    if rules.is_empty() {
        Err(unknown(selector, key))
    } else {
        Ok(rules)
    }
}

fn unknown(selector: &str, key: &str) -> ConfigError {
    let suggestion = REGISTRY
        .iter()
        .map(|r| r.meta.name)
        .map(|name| (edit_distance(name, selector), name))
        .filter(|(d, _)| *d <= 3)
        .min()
        .map(|(_, name)| name.to_owned());
    ConfigError::UnknownRule {
        key: key.to_owned(),
        selector: selector.to_owned(),
        suggestion,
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
        self.path_globs.is_match(path.as_str())
            || path
                .file_name()
                .is_some_and(|name| self.name_globs.is_match(name))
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
