//! Requests for, and supplied results of, validations that need I/O.
//!
//! The core never accesses the file system or the network. Instead, the
//! engine computes [`Requirements`] from the documents being analyzed; the
//! caller satisfies them (stat files, load documents, check URLs with a
//! native adapter) and passes the outcomes back in. This keeps network
//! access out of parsing and rules, deduplicates requests, and lets tests
//! supply deterministic results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::source::RelPath;

/// Information the engine needs from the caller to perform all checks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Requirements {
    /// Paths whose existence is unknown.
    pub paths: BTreeSet<RelPath>,
    /// Text documents whose content is needed (cross-document anchors).
    pub documents: BTreeSet<RelPath>,
    /// Directories whose complete listing is needed (organization rules).
    pub directories: BTreeSet<RelPath>,
    /// External URLs to validate, deduplicated.
    pub urls: BTreeSet<String>,
}

impl Requirements {
    /// Whether nothing is required.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
            && self.documents.is_empty()
            && self.directories.is_empty()
            && self.urls.is_empty()
    }
}

/// Result of validating one external resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "outcome")]
pub enum ResourceOutcome {
    /// The resource is available.
    Valid,
    /// The resource definitely does not exist (for example HTTP 404/410).
    Invalid {
        /// Explanation, such as the status code.
        reason: String,
    },
    /// The server could not be reached (DNS, connection, TLS failure).
    Unreachable {
        /// Explanation.
        reason: String,
    },
    /// The server refused because of rate limiting (HTTP 429).
    RateLimited,
    /// The server denied access (HTTP 401/403).
    PermissionDenied {
        /// HTTP status code.
        status: u16,
    },
    /// The request timed out.
    Timeout,
    /// The resource was deliberately not checked.
    NotChecked {
        /// Why, for example "private network address".
        reason: String,
    },
}

impl ResourceOutcome {
    /// Whether this outcome confirms that the resource is broken. Only
    /// confirmed failures become diagnostics; everything else is reported as
    /// a skipped check.
    #[must_use]
    pub fn is_confirmed_broken(&self) -> bool {
        matches!(self, ResourceOutcome::Invalid { .. })
    }
}

impl fmt::Display for ResourceOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResourceOutcome::Valid => f.write_str("valid"),
            ResourceOutcome::Invalid { reason } => write!(f, "invalid ({reason})"),
            ResourceOutcome::Unreachable { reason } => write!(f, "unreachable ({reason})"),
            ResourceOutcome::RateLimited => f.write_str("rate limited by the server"),
            ResourceOutcome::PermissionDenied { status } => {
                write!(f, "access denied by the server (HTTP {status})")
            }
            ResourceOutcome::Timeout => f.write_str("request timed out"),
            ResourceOutcome::NotChecked { reason } => write!(f, "not checked ({reason})"),
        }
    }
}

/// Outcomes of external validations supplied by the caller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceResults {
    enabled: bool,
    outcomes: BTreeMap<String, ResourceOutcome>,
}

impl ResourceResults {
    /// External validation was not performed; resource-dependent rules stay
    /// silent.
    #[must_use]
    pub fn disabled() -> Self {
        Self::default()
    }

    /// External validation was performed; URLs without an outcome are
    /// reported as not checked.
    #[must_use]
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            outcomes: BTreeMap::new(),
        }
    }

    /// Records the outcome for a URL.
    pub fn insert(&mut self, url: impl Into<String>, outcome: ResourceOutcome) {
        self.outcomes.insert(url.into(), outcome);
    }

    /// Whether external validation was performed.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The outcome for a URL.
    #[must_use]
    pub fn get(&self, url: &str) -> Option<&ResourceOutcome> {
        self.outcomes.get(url)
    }

    /// All outcomes.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ResourceOutcome)> {
        self.outcomes.iter().map(|(k, v)| (k.as_str(), v))
    }
}
