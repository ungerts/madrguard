//! Front matter checks (`[metadata]`). The policies for single fields are in
//! [`policy`].

use serde::{Deserialize, Serialize};

use super::policy::{self, Condition, FieldPolicy};
use super::{ConfigError, range};

/// `[metadata]`: front matter checks and metadata policies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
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

impl MetadataConfig {
    /// Checks all values and compiles `required_when` of each entry of
    /// `fields`, in the same order.
    pub(super) fn compile(&self) -> Result<Vec<Option<Condition>>, ConfigError> {
        range(
            "metadata.max_line_length",
            self.max_line_length as u64,
            20,
            10_000,
        )?;
        policy::compile(&self.fields)
    }
}
