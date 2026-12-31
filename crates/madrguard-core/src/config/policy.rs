//! Project-specific metadata policies (`[[metadata.fields]]`).

use std::collections::BTreeSet;

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::{ConfigError, FileMatcher, limits};
use crate::source::RelPath;

/// What a project expects of one metadata field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct FieldPolicy {
    /// The metadata key.
    pub name: String,
    /// Whether every ADR must have the field.
    #[serde(default)]
    pub required: bool,
    /// Conditions under which the field is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_when: Option<RequiredWhen>,
    /// Expected type; any text or list of texts when absent.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub field_type: Option<FieldType>,
    /// Allowed values (of each item, for lists).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    /// Pattern that the whole value (each item, for lists) must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Pattern>,
}

impl FieldPolicy {
    /// A policy for the field `name` that demands nothing yet.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            required: false,
            required_when: None,
            field_type: None,
            values: None,
            pattern: None,
        }
    }
}

/// Conditions that must all hold; within a list, one match suffices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct RequiredWhen {
    /// Statuses such as `accepted`; `superseded` also covers
    /// `superseded by ADR-0005`.
    pub status: Vec<String>,
    /// Glob patterns of project-relative paths, as in `files.include`.
    pub paths: Vec<String>,
}

/// Type of a metadata value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum FieldType {
    /// A single value.
    Text,
    /// A list of texts.
    List,
    /// A calendar date (`YYYY-MM-DD`).
    Date,
    /// An unquoted integer.
    Integer,
    /// Unquoted `true` or `false`.
    Boolean,
}

/// A regular expression that is compiled once, when the configuration is
/// read, and always matches the whole value.
#[derive(Debug, Clone)]
pub struct Pattern {
    source: String,
    regex: Regex,
    /// Compiled size, if [`Limits`](super::Limits) apply.
    size: usize,
}

impl Pattern {
    /// Compiles a pattern.
    ///
    /// # Errors
    ///
    /// Returns a description of the problem for an invalid pattern.
    pub fn new(source: &str) -> Result<Self, String> {
        // Compiled alone first: errors then quote the pattern as written, and
        // an unbalanced `)` cannot escape the group added below.
        Regex::new(source).map_err(|e| e.to_string())?;
        Self::anchored(source, 0)
    }

    /// Compiles a pattern that is valid on its own.
    fn anchored(source: &str, size: usize) -> Result<Self, String> {
        let regex = Regex::new(&format!(r"\A(?:{source})\z")).map_err(|e| e.to_string())?;
        Ok(Self {
            source: source.to_owned(),
            regex,
            size,
        })
    }

    /// The pattern as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Whether the whole of `value` matches.
    #[must_use]
    pub fn matches(&self, value: &str) -> bool {
        if !limits::admit_match(value, self.size) {
            return false;
        }
        let matches = self.regex.is_match(value);
        if !matches {
            limits::record_mismatch(&self.source);
        }
        matches
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for Pattern {}

impl Serialize for Pattern {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.source)
    }
}

impl<'de> Deserialize<'de> for Pattern {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = String::deserialize(deserializer)?;
        let pattern = match limits::admit_pattern(&source).map_err(de::Error::custom)? {
            0 => Pattern::new(&source),
            size => Pattern::anchored(&source, size),
        };
        pattern.map_err(|e| de::Error::custom(format!("invalid pattern `{source}`: {e}")))
    }
}

/// A [`RequiredWhen`] with compiled globs.
#[derive(Debug, Clone)]
pub(crate) struct Condition {
    status: Vec<String>,
    paths: FileMatcher,
}

impl Condition {
    fn new(when: &RequiredWhen) -> Result<Self, ConfigError> {
        Ok(Self {
            status: when.status.clone(),
            paths: FileMatcher::new(&when.paths, "metadata.fields.required_when.paths")?,
        })
    }

    /// Whether the conditions hold for a document whose path may be unknown;
    /// `None` if that depends on the path.
    #[must_use]
    pub(crate) fn decide(&self, status: Option<&str>, path: Option<&RelPath>) -> Option<bool> {
        let status_holds = self.status.is_empty()
            || status.is_some_and(|s| self.status.iter().any(|w| has_status(s, w)));
        if !status_holds || self.paths.is_empty() {
            return Some(status_holds);
        }
        path.map(|p| self.paths.matches(p))
    }
}

/// Whether `status` is `wanted`, possibly followed by further words
/// (`superseded by ADR-0005`). Case is ignored.
fn has_status(status: &str, wanted: &str) -> bool {
    let status = status.trim().to_lowercase();
    status
        .strip_prefix(&wanted.trim().to_lowercase())
        .is_some_and(|rest| {
            !rest.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_')
        })
}

/// Validates `metadata.fields` and compiles the condition of each field.
pub(super) fn compile(fields: &[FieldPolicy]) -> Result<Vec<Option<Condition>>, ConfigError> {
    let mut names = BTreeSet::new();
    let mut conditions = Vec::new();
    for field in fields {
        let name = &field.name;
        let invalid = |message: String| ConfigError::InvalidValue {
            key: "metadata.fields".into(),
            message,
        };
        if name.is_empty() || name.trim() != name {
            return Err(invalid(format!(
                "`{name}` is not a field name; it must not be empty or start or end with spaces"
            )));
        }
        if !names.insert(name) {
            return Err(invalid(format!("field `{name}` is defined twice")));
        }
        if let Some(values) = &field.values
            && (values.is_empty() || values.iter().any(|v| v.trim().is_empty()))
        {
            return Err(invalid(format!(
                "`values` of field `{name}` must be a list of non-empty texts"
            )));
        }
        let Some(when) = &field.required_when else {
            conditions.push(None);
            continue;
        };
        if field.required {
            return Err(invalid(format!(
                "field `{name}` has both `required = true` and `required_when`; use one of them"
            )));
        }
        if when.status.is_empty() && when.paths.is_empty() {
            return Err(invalid(format!(
                "`required_when` of field `{name}` needs `status` or `paths`"
            )));
        }
        if when.status.iter().any(|s| s.trim().is_empty()) {
            return Err(invalid(format!(
                "`required_when.status` of field `{name}` must not contain empty texts"
            )));
        }
        conditions.push(Some(Condition::new(when)?));
    }
    Ok(conditions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn patterns_match_the_whole_value() {
        let p = Pattern::new("a|ab").expect("valid");
        assert!(p.matches("a") && p.matches("ab"));
        assert!(!p.matches("abc") && !p.matches("xa") && !p.matches("a\n"));
        let upper = Pattern::new(r"\p{Lu}.*").expect("valid");
        assert!(upper.matches("\u{c4}rger"));
        for text in ["[", "a)(b", "(?=a)"] {
            assert!(Pattern::new(text).is_err(), "{text}");
        }
    }

    #[test]
    fn statuses_match_by_leading_words() {
        assert!(has_status("Superseded by ADR-0005", "superseded"));
        assert!(has_status("accepted", "Accepted"));
        assert!(has_status("in review (June)", "in review"));
        assert!(!has_status("accepted-draft", "accepted"));
        assert!(!has_status("acceptedly", "accepted"));
        assert!(!has_status("proposed", "accepted"));
    }

    #[test]
    fn conditions_are_combined() {
        let when = RequiredWhen {
            status: vec!["accepted".into(), "proposed".into()],
            paths: vec!["docs/platform/**".into()],
        };
        let inside = RelPath::new("docs/platform/0001-a.md").expect("path");
        let outside = RelPath::new("docs/0001-a.md").expect("path");
        let condition = Condition::new(&when).expect("valid");
        let decide = |status, path| condition.decide(status, path);
        assert_eq!(decide(Some("proposed"), Some(&inside)), Some(true));
        assert_eq!(decide(Some("rejected"), Some(&inside)), Some(false));
        assert_eq!(decide(None, Some(&inside)), Some(false));
        assert_eq!(decide(Some("accepted"), Some(&outside)), Some(false));

        // Without a path, only the status can decide.
        assert_eq!(decide(Some("proposed"), None), None);
        assert_eq!(decide(Some("rejected"), None), Some(false));
        let when = RequiredWhen {
            paths: Vec::new(),
            ..when
        };
        let condition = Condition::new(&when).expect("valid");
        assert_eq!(condition.decide(Some("proposed"), None), Some(true));
    }

    #[test]
    fn parses_and_round_trips() {
        let text = r#"
[metadata]
max_line_length = 100

[[metadata.fields]]
name = "team"
required = true
values = ["platform", "payments"]

[[metadata.fields]]
name = "ticket"
type = "text"
pattern = "[A-Z]+-[0-9]+"
required_when = { status = ["accepted"], paths = ["docs/**"] }
"#;
        let config = Config::from_toml_str(text).expect("valid");
        assert_eq!(config.metadata.fields.len(), 2);
        assert_eq!(config.metadata.fields[1].field_type, Some(FieldType::Text));
        let again = toml::to_string(&config).expect("serializable");
        assert_eq!(Config::from_toml_str(&again), Ok(config));
    }

    #[test]
    fn rejects_invalid_policies() {
        for (body, expected) in [
            ("required = true", "missing field `name`"),
            ("name = ''", "not a field name"),
            ("name = 'a'\nrequird = true", "unknown field"),
            ("name = 'a'\ntype = 'number'", "unknown variant"),
            ("name = 'a'\nvalues = []", "non-empty texts"),
            ("name = 'a'\npattern = '['", "invalid pattern `[`"),
            (
                "name = 'a'\nrequired_when = {}",
                "needs `status` or `paths`",
            ),
            (
                "name = 'a'\nrequired_when = { paths = ['['] }",
                "invalid glob",
            ),
            (
                "name = 'a'\nrequired = true\nrequired_when = { status = ['x'] }",
                "use one of them",
            ),
            (
                "name = 'a'\n[[metadata.fields]]\nname = 'a'",
                "defined twice",
            ),
        ] {
            let error = Config::from_toml_str(&format!("[[metadata.fields]]\n{body}\n"))
                .expect_err(body)
                .to_string();
            assert!(error.contains(expected), "{body}: {error}");
        }
    }
}
