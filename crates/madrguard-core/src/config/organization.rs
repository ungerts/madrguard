//! ADR directory conventions (`[organization]`).

use serde::{Deserialize, Serialize};

use super::{ConfigError, FileMatcher, range};

/// `[organization]`: ADR directory conventions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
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

impl OrganizationConfig {
    /// Checks and compiles the globs of `ignore`.
    pub(super) fn compile_ignore(&self) -> Result<FileMatcher, ConfigError> {
        FileMatcher::new(&self.ignore, "organization.ignore")
    }

    /// Checks `number_width`.
    pub(super) fn validate_number_width(&self) -> Result<(), ConfigError> {
        range("organization.number_width", self.number_width as u64, 1, 9)
    }

    /// Checks `start_numbers`.
    pub(super) fn validate_start_numbers(&self) -> Result<(), ConfigError> {
        if self.start_numbers.is_empty() {
            return Err(ConfigError::InvalidValue {
                key: "organization.start_numbers".into(),
                message: "must contain at least one number".into(),
            });
        }
        Ok(())
    }
}
