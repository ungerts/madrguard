//! File system access shared by the native madrguard front ends.
//!
//! `madrguard-core` performs no I/O. This crate answers its questions from
//! the local disk: it finds the project and its configuration ([`project`]),
//! discovers ADR files, and fills a workspace with their contents and with
//! facts about paths ([`load`]). It makes paths safe to show ([`display`]), but
//! never prints and never uses the network.

pub mod display;
pub mod load;
pub mod project;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use madrguard_core::CalendarDate;
use thiserror::Error;

/// Errors of project and file discovery.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FsError {
    /// A given path is missing, of the wrong kind, or outside the project, or
    /// the given paths belong to different projects.
    #[error("{0}")]
    Path(String),
    /// Invalid configuration.
    #[error("{shown}")]
    Config {
        /// The configuration file, if the problem lies in one.
        path: Option<PathBuf>,
        /// What is wrong, unchanged. For an editor, which shows text only.
        message: String,
        /// The same for terminals and logs, escaped as in [`display`].
        shown: String,
    },
    /// I/O failure.
    #[error("{0}")]
    Io(String),
}

/// The current UTC date, or `None` if the system clock is not usable.
#[must_use]
pub fn current_date() -> Option<CalendarDate> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    CalendarDate::from_unix_days(u32::try_from(elapsed.as_secs() / 86_400).ok()?)
}
