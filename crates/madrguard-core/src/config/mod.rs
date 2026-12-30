//! Typed, validated configuration.
//!
//! Loading (finding and reading `madrguard.toml`) is the caller's job; this
//! module only parses text and validates values, so the CLI, tests and the
//! WebAssembly bindings share the same semantics. Precedence is:
//! built-in defaults, then repository configuration, then explicit caller
//! overrides (applied by mutating the public fields before validation).

mod limits;
mod policy;
mod selector;

pub use limits::Limits;
pub use policy::{FieldPolicy, FieldType, Pattern, RequiredWhen};
pub(crate) use selector::edit_distance as edit_distance_for_suggestions;
pub use selector::{
    CancelledSelector, FileMatcher, cancelled_selectors, matching_rules, resolve_rules,
    suggest_rule,
};

use std::collections::BTreeMap;

use policy::Condition;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::diagnostics::Severity;
use crate::formats::InputFormat;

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
pub enum Profile {
    /// MADR 4.x.
    #[default]
    #[serde(rename = "madr-4")]
    Madr4,
}

/// `[lint]`: rule selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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

/// `[files]`: which files are linted when a directory is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FilesConfig {
    /// ADR formats to analyze. YADR (YAML) is opt-in, so that YAML files
    /// are never mistaken for ADRs by default.
    pub formats: Vec<InputFormat>,
    /// Glob patterns (project-relative) of files to lint.
    pub include: Vec<String>,
    /// Glob patterns of files not to lint.
    pub exclude: Vec<String>,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            formats: vec![InputFormat::Madr],
            include: vec!["**/*.md".to_owned()],
            exclude: Vec::new(),
        }
    }
}

impl FilesConfig {
    /// Whether `format` is enabled.
    #[must_use]
    pub fn enables(&self, format: InputFormat) -> bool {
        self.formats.contains(&format)
    }

    /// Whether `path` has the extension of an enabled format.
    #[must_use]
    pub fn is_adr_path(&self, path: &crate::source::RelPath) -> bool {
        self.formats.iter().any(|f| f.matches_path(path))
    }
}

/// `[links]`: link validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LinksConfig {
    /// Validate external links over the network (opt-in).
    pub network: bool,
    /// Per-request timeout.
    pub timeout_seconds: u64,
    /// Maximum concurrent requests.
    pub max_concurrent: usize,
    /// Maximum redirects to follow.
    pub max_redirects: usize,
    /// Retries for transient failures (timeouts, connection errors).
    pub max_retries: usize,
    /// Allow requests to loopback, private and link-local addresses.
    pub allow_private_hosts: bool,
    /// URL prefixes that are never checked.
    pub exclude: Vec<String>,
}

impl Default for LinksConfig {
    fn default() -> Self {
        Self {
            network: false,
            timeout_seconds: 10,
            max_concurrent: 8,
            max_redirects: 5,
            max_retries: 1,
            allow_private_hosts: false,
            exclude: Vec::new(),
        }
    }
}

/// `[organization]`: ADR directory conventions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrganizationConfig {
    /// Number of digits in ADR file names.
    pub number_width: usize,
    /// Allowed numbers for the first ADR.
    pub start_numbers: Vec<u32>,
    /// Whether gaps in numbering are reported.
    pub require_contiguous_numbers: bool,
    /// Glob patterns of files in ADR directories that organization rules
    /// ignore. Patterns without `/` match file names; others match
    /// project-relative paths.
    pub ignore: Vec<String>,
}

impl Default for OrganizationConfig {
    fn default() -> Self {
        Self {
            number_width: 4,
            start_numbers: vec![0, 1],
            require_contiguous_numbers: true,
            ignore: [
                "README.md",
                "readme.md",
                "index.md",
                "template.md",
                "adr-template.md",
                ".*",
            ]
            .map(str::to_owned)
            .to_vec(),
        }
    }
}

/// Preferred unordered list marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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
pub struct StyleConfig {
    /// Unordered list marker convention.
    pub list_marker: ListMarkerStyle,
}

/// `[metadata]`: front matter checks and metadata policies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetadataConfig {
    /// Maximum front matter line length in characters.
    pub max_line_length: usize,
    /// Project-specific policies for metadata fields.
    pub fields: Vec<FieldPolicy>,
}

impl Default for MetadataConfig {
    fn default() -> Self {
        Self {
            max_line_length: 80,
            fields: Vec::new(),
        }
    }
}

/// The complete configuration (`madrguard.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
    pub(crate) fn compile(&self) -> Result<Matchers, ConfigError> {
        resolve_rules(self)?;
        self.validate_formats()?;
        limits::check_globs(self)?;
        FileMatcher::new(&self.files.include, "files.include")?;
        FileMatcher::new(&self.files.exclude, "files.exclude")?;
        let organization_ignore =
            FileMatcher::new(&self.organization.ignore, "organization.ignore")?;
        range("links.timeout_seconds", self.links.timeout_seconds, 1, 300)?;
        range(
            "links.max_concurrent",
            self.links.max_concurrent as u64,
            1,
            64,
        )?;
        range(
            "links.max_redirects",
            self.links.max_redirects as u64,
            0,
            20,
        )?;
        range("links.max_retries", self.links.max_retries as u64, 0, 5)?;
        range(
            "organization.number_width",
            self.organization.number_width as u64,
            1,
            9,
        )?;
        range(
            "metadata.max_line_length",
            self.metadata.max_line_length as u64,
            20,
            10_000,
        )?;
        let required_when = policy::compile(&self.metadata.fields)?;
        if self.organization.start_numbers.is_empty() {
            return Err(ConfigError::InvalidValue {
                key: "organization.start_numbers".into(),
                message: "must contain at least one number".into(),
            });
        }
        for prefix in &self.links.exclude {
            if prefix.trim().is_empty() {
                return Err(ConfigError::InvalidValue {
                    key: "links.exclude".into(),
                    message: "entries must not be empty".into(),
                });
            }
        }
        Ok(Matchers {
            organization_ignore,
            required_when,
        })
    }
}

impl Config {
    fn validate_formats(&self) -> Result<(), ConfigError> {
        let invalid = |message: &str| ConfigError::InvalidValue {
            key: "files.formats".into(),
            message: message.into(),
        };
        if self.files.formats.is_empty() {
            return Err(invalid("must contain at least one format"));
        }
        let mut seen = Vec::new();
        for format in &self.files.formats {
            if seen.contains(format) {
                return Err(invalid(&format!("`{format}` is listed twice")));
            }
            seen.push(*format);
        }
        // Enabling YADR without including any YAML file would silently
        // check nothing in directories.
        if self.files.enables(InputFormat::Yadr)
            && !self.files.include.iter().any(|p| {
                let p = p.to_ascii_lowercase();
                p.ends_with('*') || p.ends_with(".yaml") || p.ends_with(".yml")
            })
        {
            return Err(ConfigError::InvalidValue {
                key: "files.include".into(),
                message: "\"yadr\" is enabled in `files.formats`, but no pattern matches YAML files; add one such as \"docs/decisions/**/*.yaml\"".into(),
            });
        }
        Ok(())
    }
}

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
    use crate::input::ConfigInput;

    #[test]
    fn formats_default_to_madr_and_yadr_is_opt_in() {
        assert_eq!(Config::default().files.formats, vec![InputFormat::Madr]);
        let config = Config::from_toml_str(
            "[files]\nformats = [\"madr\", \"yadr\"]\ninclude = [\"**/*.md\", \"adr/**/*.yaml\"]\n",
        )
        .expect("valid");
        assert!(config.files.enables(InputFormat::Yadr));
        assert!(
            config
                .files
                .is_adr_path(&crate::source::RelPath::new("adr/0001-a.yaml").expect("path"))
        );
        assert!(
            !Config::default()
                .files
                .is_adr_path(&crate::source::RelPath::new("adr/0001-a.yaml").expect("path"))
        );
    }

    #[test]
    fn invalid_formats_are_rejected() {
        for text in [
            "[files]\nformats = []\n",
            "[files]\nformats = [\"madr\", \"madr\"]\n",
            "[files]\nformats = [\"yadr\"]\n",
        ] {
            assert!(
                matches!(
                    Config::from_toml_str(text),
                    Err(ConfigError::InvalidValue { .. })
                ),
                "{text}"
            );
        }
        assert!(matches!(
            Config::from_toml_str("[files]\nformats = [\"json\"]\n"),
            Err(ConfigError::Parse(_))
        ));
    }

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
}
