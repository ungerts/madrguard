//! Link validation (`[links]`).

use serde::{Deserialize, Serialize};

use super::{ConfigError, range};

/// `[links]`: link validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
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

impl LinksConfig {
    /// Checks the timeout and the numbers of requests, redirects and retries.
    pub(super) fn validate_ranges(&self) -> Result<(), ConfigError> {
        range("links.timeout_seconds", self.timeout_seconds, 1, 300)?;
        range("links.max_concurrent", self.max_concurrent as u64, 1, 64)?;
        range("links.max_redirects", self.max_redirects as u64, 0, 20)?;
        range("links.max_retries", self.max_retries as u64, 0, 5)
    }

    /// Checks the URL prefixes of `exclude`.
    pub(super) fn validate_exclude(&self) -> Result<(), ConfigError> {
        for prefix in &self.exclude {
            if prefix.trim().is_empty() {
                return Err(ConfigError::InvalidValue {
                    key: "links.exclude".into(),
                    message: "entries must not be empty".into(),
                });
            }
        }
        Ok(())
    }
}
