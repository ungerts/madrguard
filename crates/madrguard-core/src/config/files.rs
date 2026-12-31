//! Selection of the files to lint (`[files]`).

use serde::{Deserialize, Serialize};

use super::{ConfigError, FileMatcher};
use crate::formats::InputFormat;

/// `[files]`: which files are linted when a directory is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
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

    /// Checks `formats`, and that `include` covers them.
    pub(super) fn validate_formats(&self) -> Result<(), ConfigError> {
        let invalid = |message: &str| ConfigError::InvalidValue {
            key: "files.formats".into(),
            message: message.into(),
        };
        if self.formats.is_empty() {
            return Err(invalid("must contain at least one format"));
        }
        let mut seen = Vec::new();
        for format in &self.formats {
            if seen.contains(format) {
                return Err(invalid(&format!("`{format}` is listed twice")));
            }
            seen.push(*format);
        }
        // Enabling YADR without including any YAML file would silently
        // check nothing in directories.
        if self.enables(InputFormat::Yadr)
            && !self.include.iter().any(|p| {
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

    /// Checks the globs of `include` and `exclude`.
    pub(super) fn validate_globs(&self) -> Result<(), ConfigError> {
        FileMatcher::new(&self.include, "files.include")?;
        FileMatcher::new(&self.exclude, "files.exclude")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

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
}
