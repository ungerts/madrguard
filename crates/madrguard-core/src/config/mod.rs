//! Typed, validated configuration.
//!
//! Loading (finding and reading `madrguard.toml`) is the caller's job; this
//! module only parses text and validates values, so the CLI, tests and the
//! WebAssembly bindings share the same semantics. Precedence is:
//! built-in defaults, then repository configuration, then explicit caller
//! overrides (applied by mutating the public fields before validation).

mod files;
mod limits;
mod links;
mod metadata;
mod organization;
mod policy;
mod selector;

pub use files::FilesConfig;
pub use limits::Limits;
pub use links::LinksConfig;
pub use metadata::MetadataConfig;
pub use organization::OrganizationConfig;
pub use policy::{FieldPolicy, FieldType, Pattern, RequiredWhen};
pub(crate) use selector::resolve_rules;
pub use selector::{
    CancelledSelector, FileMatcher, cancelled_selectors, matching_rules, suggest_rule,
};

use std::collections::BTreeMap;

use policy::Condition;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::diagnostics::Severity;

/// Configuration error.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    /// The TOML could not be parsed or has unknown/mistyped keys.
    #[error("invalid configuration: {0}")]
    Parse(String),
    /// A rule selector matches no rule.
    #[error("unknown rule selector `{selector}` in `{key}`{}", suggestion.as_ref().map(|s| format!(" (did you mean `{s}`?)")).unwrap_or_default())]
    UnknownRule {
        /// Configuration key, such as `lint.select`.
        key: String,
        /// The offending selector.
        selector: String,
        /// A close match, if any.
        suggestion: Option<String>,
    },
    /// A value is out of range or otherwise invalid.
    #[error("invalid value for `{key}`: {message}")]
    InvalidValue {
        /// Configuration key.
        key: String,
        /// What is wrong.
        message: String,
    },
}

/// MADR template profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Profile {
    /// MADR 4.x.
    #[default]
    #[serde(rename = "madr-4")]
    Madr4,
}

/// `[lint]`: rule selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct LintConfig {
    /// Template profile.
    pub profile: Profile,
    /// Rule selectors to enable: IDs, ID prefixes (`MG`, `MG3`) or names.
    pub select: Vec<String>,
    /// Rule selectors to disable; applied after `select`.
    pub ignore: Vec<String>,
    /// Minimum severity that makes a run fail.
    pub fail_on: Severity,
}

impl Default for LintConfig {
    fn default() -> Self {
        Self {
            profile: Profile::Madr4,
            select: vec!["MG".to_owned()],
            ignore: Vec::new(),
            fail_on: Severity::Warning,
        }
    }
}

/// Preferred unordered list marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ListMarkerStyle {
    /// `*` (the MADR convention).
    #[default]
    #[serde(rename = "*")]
    Asterisk,
    /// `-`.
    #[serde(rename = "-")]
    Dash,
    /// `+`.
    #[serde(rename = "+")]
    Plus,
    /// Whatever the first list item in the document uses.
    #[serde(rename = "consistent")]
    Consistent,
}

impl ListMarkerStyle {
    /// The required marker character, if fixed.
    #[must_use]
    pub fn marker(self) -> Option<char> {
        match self {
            ListMarkerStyle::Asterisk => Some('*'),
            ListMarkerStyle::Dash => Some('-'),
            ListMarkerStyle::Plus => Some('+'),
            ListMarkerStyle::Consistent => None,
        }
    }
}

/// `[style]`: Markdown style.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct StyleConfig {
    /// Unordered list marker convention.
    pub list_marker: ListMarkerStyle,
}

/// The complete configuration (`madrguard.toml`).
///
/// Every release can add settings. Outside this crate, start from
/// [`Config::default`] or [`Config::from_toml_str`] and assign the fields:
///
/// ```
/// use madrguard_core::Config;
///
/// let mut config = Config::default();
/// config.lint.select = vec!["MG1".to_owned()];
/// assert!(config.validate().is_ok());
/// ```
///
/// A struct expression does not compile, not even with `..Config::default()`:
///
/// ```compile_fail,E0639
/// use madrguard_core::Config;
///
/// let config = Config { ..Config::default() };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct Config {
    /// Rule selection.
    pub lint: LintConfig,
    /// Severity overrides by rule ID or name.
    pub severity: BTreeMap<String, Severity>,
    /// File selection.
    pub files: FilesConfig,
    /// Link validation.
    pub links: LinksConfig,
    /// ADR directory conventions.
    pub organization: OrganizationConfig,
    /// Markdown style.
    pub style: StyleConfig,
    /// Front matter checks.
    pub metadata: MetadataConfig,
}

/// The globs that rules evaluate, compiled from a validated [`Config`].
#[derive(Debug, Clone)]
pub(crate) struct Matchers {
    /// `organization.ignore`.
    pub organization_ignore: FileMatcher,
    /// `required_when` of each entry of `metadata.fields`, in the same order.
    pub required_when: Vec<Option<Condition>>,
}

impl Config {
    /// Parses and validates TOML configuration text.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for syntax errors, unknown keys, mistyped
    /// values, unknown rules and out-of-range values.
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let config: Config = toml::from_str(text)
            .map_err(|e| ConfigError::Parse(e.to_string().trim().to_owned()))?;
        config.validate()?;
        Ok(config)
    }

    /// Validates all values.
    ///
    /// # Errors
    ///
    /// Returns the first problem found.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.compile().map(|_| ())
    }

    /// Validates all values and returns the compiled globs, so that rules
    /// cannot meet an invalid one.
    ///
    /// Each section checks its own values. The order of the calls decides which
    /// of several errors is reported; some sections are therefore checked in
    /// several steps.
    pub(crate) fn compile(&self) -> Result<Matchers, ConfigError> {
        resolve_rules(self)?;
        self.files.validate_formats()?;
        limits::check_globs(self)?;
        self.files.validate_globs()?;
        let organization_ignore = self.organization.compile_ignore()?;
        self.links.validate_ranges()?;
        self.organization.validate_number_width()?;
        let required_when = self.metadata.compile()?;
        self.organization.validate_start_numbers()?;
        self.links.validate_exclude()?;
        Ok(Matchers {
            organization_ignore,
            required_when,
        })
    }
}

/// Checks that the value of the setting `key` is in `min..=max`.
fn range(key: &str, value: u64, min: u64, max: u64) -> Result<(), ConfigError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ConfigError::InvalidValue {
            key: key.to_owned(),
            message: format!("{value} is outside the allowed range {min}..={max}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Linter;
    use crate::formats::InputFormat;
    use crate::input::ConfigInput;

    #[test]
    fn defaults_are_valid() {
        assert!(Config::default().validate().is_ok());
        assert_eq!(Config::from_toml_str(""), Ok(Config::default()));
    }

    #[test]
    fn parses_full_example() {
        let text = r#"
[lint]
profile = "madr-4"
select = ["MG"]
ignore = ["MG4"]
fail_on = "error"

[severity]
MG101 = "error"
broken-external-link = "warning"

[files]
include = ["docs/adr/**/*.md"]
exclude = ["**/template.md"]

[links]
network = false
timeout_seconds = 10
max_concurrent = 8

[organization]
number_width = 4
require_contiguous_numbers = true

[style]
list_marker = "-"

[metadata]
max_line_length = 100
"#;
        let config = Config::from_toml_str(text).expect("valid");
        assert_eq!(config.lint.fail_on, Severity::Error);
        assert_eq!(config.style.list_marker, ListMarkerStyle::Dash);
        assert_eq!(config.metadata.max_line_length, 100);
        assert_eq!(config.files.exclude, vec!["**/template.md"]);
    }

    #[test]
    fn rejects_unknown_keys_and_bad_types() {
        assert!(matches!(
            Config::from_toml_str("[lint]\nselct = []\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::from_toml_str("[unknown]\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::from_toml_str("[links]\nnetwork = \"yes\"\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::from_toml_str("[lint]\nprofile = \"madr-2\"\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::from_toml_str("[severity]\nMG101 = \"fatal\"\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::from_toml_str("[lint\n"),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn rejects_unknown_rules_with_suggestion() {
        let err =
            Config::from_toml_str("[lint]\nignore = [\"missing-titel\"]\n").expect_err("error");
        assert_eq!(
            err,
            ConfigError::UnknownRule {
                key: "lint.ignore".into(),
                selector: "missing-titel".into(),
                suggestion: Some("missing-title".into()),
            }
        );
        assert!(matches!(
            Config::from_toml_str("[severity]\nMG999 = \"error\"\n"),
            Err(ConfigError::UnknownRule { .. })
        ));
    }

    #[test]
    fn rejects_out_of_range_values_and_bad_globs() {
        assert!(matches!(
            Config::from_toml_str("[links]\nmax_concurrent = 0\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::from_toml_str("[organization]\nnumber_width = 12\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::from_toml_str("[files]\ninclude = [\"docs/[\"]\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
        assert!(matches!(
            Config::from_toml_str("[organization]\nstart_numbers = []\n"),
            Err(ConfigError::InvalidValue { .. })
        ));
    }

    /// The error for `config`, which has to be the same whether it is written
    /// as TOML, supplied as an object or built in Rust.
    fn error_in_every_form(config: &Config) -> String {
        let text = toml::to_string(config).expect("serializable");
        let object = || ConfigInput::Object(Box::new(config.clone()));
        let error = Linter::new(config.clone()).expect_err("built in Rust");
        for (form, result) in [
            ("validate", config.validate().err()),
            ("TOML", Config::from_toml_str(&text).err()),
            (
                "TOML input",
                ConfigInput::linter(Some(ConfigInput::Toml(text))).err(),
            ),
            ("object", object().into_config().err()),
            ("object input", ConfigInput::linter(Some(object())).err()),
        ] {
            assert_eq!(result.as_ref(), Some(&error), "{form}");
        }
        error.to_string()
    }

    #[test]
    fn invalid_globs_are_rejected_in_every_form() {
        const IGNORE: &str = "invalid value for `organization.ignore`: invalid glob `a/{b`: error parsing glob 'a/{b': unclosed alternate group; missing '}' (maybe escape '{' with '[{]'?)";
        const PATHS: &str = "invalid value for `metadata.fields.required_when.paths`: invalid glob `[`: error parsing glob '[': unclosed character class; missing ']'";
        let field = |name: &str, status: &[&str], paths: &[&str]| FieldPolicy {
            name: name.to_owned(),
            required: false,
            required_when: Some(RequiredWhen {
                status: status.iter().map(|s| (*s).to_owned()).collect(),
                paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            }),
            field_type: None,
            values: None,
            pattern: None,
        };

        let mut ignore = Config::default();
        ignore.organization.ignore = vec!["*.txt".into(), "a/{b".into(), "[".into()];
        assert_eq!(error_in_every_form(&ignore), IGNORE);

        // Also if the status alone would decide, and in a later field.
        let mut paths = Config::default();
        paths.metadata.fields = vec![
            field("a", &[], &["docs/**"]),
            field("b", &["accepted"], &["docs/**", "["]),
        ];
        assert_eq!(error_in_every_form(&paths), PATHS);

        // Which of several errors is reported does not change.
        let mut both = paths.clone();
        both.organization = ignore.organization;
        both.links.max_concurrent = 0;
        assert_eq!(error_in_every_form(&both), IGNORE);
        paths.organization.start_numbers.clear();
        assert_eq!(error_in_every_form(&paths), PATHS);
        paths.organization.number_width = 0;
        assert!(error_in_every_form(&paths).contains("`organization.number_width`"));
        // Unknown keys come before invalid values.
        let error = Config::from_toml_str("[organization]\nignore = [\"[\"]\nignroe = []\n")
            .expect_err("unknown key");
        assert!(matches!(error, ConfigError::Parse(m) if m.contains("unknown field `ignroe`")));
    }

    /// Fixes which of several errors is reported. The configuration has every
    /// error at once; each step expects the error of one check and repairs it.
    #[test]
    fn errors_are_reported_in_a_fixed_order() {
        type Repair = fn(&mut Config);
        let limits = Limits {
            patterns: 1,
            pattern_bytes: 1,
            compiled_bytes: 1,
            glob_bytes: 100,
            matching: 1,
        };
        let globs = || vec!["[".to_owned()];
        let mut config = Config::default();
        config.lint.select = vec!["MG9".into()];
        config.lint.ignore = vec!["missing-titel".into()];
        config.severity.insert("MG999".into(), Severity::Error);
        config.files = FilesConfig {
            formats: Vec::new(),
            include: globs(),
            exclude: globs(),
        };
        config.links = LinksConfig {
            timeout_seconds: 301,
            max_concurrent: 0,
            max_redirects: 21,
            max_retries: 6,
            exclude: vec![" ".into()],
            ..LinksConfig::default()
        };
        config.organization.number_width = 10;
        config.organization.start_numbers.clear();
        config.organization.ignore = vec!["[".repeat(101)];
        config.metadata.max_line_length = 19;
        config.metadata.fields = vec![FieldPolicy {
            name: String::new(),
            required: false,
            required_when: Some(RequiredWhen {
                status: Vec::new(),
                paths: globs(),
            }),
            field_type: None,
            values: None,
            pattern: None,
        }];

        let steps: [(&str, Repair); 19] = [
            ("unknown rule selector `MG9` in `lint.select`", |c| {
                c.lint.select = vec!["MG".into()];
            }),
            (
                "unknown rule selector `missing-titel` in `lint.ignore` (did you mean `missing-title`?)",
                |c| c.lint.ignore.clear(),
            ),
            ("unknown rule selector `MG999` in `severity`", |c| {
                c.severity.clear();
            }),
            (
                "invalid value for `files.formats`: must contain at least one format",
                |c| c.files.formats = vec![InputFormat::Yadr; 2],
            ),
            (
                "invalid value for `files.formats`: `yadr` is listed twice",
                |c| c.files.formats.truncate(1),
            ),
            (
                "invalid value for `files.include`: \"yadr\" is enabled in `files.formats`, but no pattern matches YAML files; add one such as \"docs/decisions/**/*.yaml\"",
                |c| c.files.formats = vec![InputFormat::Madr],
            ),
            (
                "invalid value for `organization.ignore`: the globs of all settings are longer than 100 bytes in total",
                |c| c.organization.ignore = vec!["[".into()],
            ),
            (
                "invalid value for `files.include`: invalid glob `[`: error parsing glob '[': unclosed character class; missing ']'",
                |c| c.files.include.clear(),
            ),
            (
                "invalid value for `files.exclude`: invalid glob `[`: error parsing glob '[': unclosed character class; missing ']'",
                |c| c.files.exclude.clear(),
            ),
            (
                "invalid value for `organization.ignore`: invalid glob `[`: error parsing glob '[': unclosed character class; missing ']'",
                |c| c.organization.ignore.clear(),
            ),
            (
                "invalid value for `links.timeout_seconds`: 301 is outside the allowed range 1..=300",
                |c| c.links.timeout_seconds = 300,
            ),
            (
                "invalid value for `links.max_concurrent`: 0 is outside the allowed range 1..=64",
                |c| c.links.max_concurrent = 64,
            ),
            (
                "invalid value for `links.max_redirects`: 21 is outside the allowed range 0..=20",
                |c| c.links.max_redirects = 20,
            ),
            (
                "invalid value for `links.max_retries`: 6 is outside the allowed range 0..=5",
                |c| c.links.max_retries = 5,
            ),
            (
                "invalid value for `organization.number_width`: 10 is outside the allowed range 1..=9",
                |c| c.organization.number_width = 9,
            ),
            (
                "invalid value for `metadata.max_line_length`: 19 is outside the allowed range 20..=10000",
                |c| c.metadata.max_line_length = 20,
            ),
            (
                "invalid value for `metadata.fields`: `` is not a field name; it must not be empty or start or end with spaces",
                |c| c.metadata.fields.clear(),
            ),
            (
                "invalid value for `organization.start_numbers`: must contain at least one number",
                |c| c.organization.start_numbers = vec![7],
            ),
            (
                "invalid value for `links.exclude`: entries must not be empty",
                |c| c.links.exclude.clear(),
            ),
        ];
        for (expected, repair) in steps {
            let error = limits.enforce(|| error_in_every_form(&config));
            assert_eq!(error.as_deref(), Ok(expected));
            repair(&mut config);
        }
        assert_eq!(config.validate(), Ok(()));
    }
}
