//! Deserializable input for front ends that receive documents and project
//! knowledge from a caller instead of reading them from disk.
//!
//! The WebAssembly bindings and the web service accept the same structures,
//! as [`output`](crate::output) makes them return the same reports.

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::config::{Config, ConfigError};
use crate::date::CalendarDate;
use crate::engine::Linter;
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// Configuration as supplied by a caller: TOML text (the same as
/// `madrguard.toml`) or an object with the same structure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigInput {
    /// TOML text.
    Toml(String),
    /// A deserialized, not yet validated configuration.
    Object(Box<Config>),
}

impl ConfigInput {
    /// Parses and validates the configuration.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TOML or invalid values.
    pub fn into_config(self) -> Result<Config, ConfigError> {
        match self {
            ConfigInput::Toml(text) => Config::from_toml_str(&text),
            ConfigInput::Object(config) => config.validate().map(|()| *config),
        }
    }

    /// Creates a linter; the default configuration applies if `config` is
    /// absent.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TOML or invalid values.
    pub fn linter(config: Option<Self>) -> Result<Linter, ConfigError> {
        Linter::new(config.map_or_else(|| Ok(Config::default()), Self::into_config)?)
    }
}

impl<'de> Deserialize<'de> for ConfigInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ConfigVisitor;

        impl<'de> Visitor<'de> for ConfigVisitor {
            type Value = ConfigInput;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("TOML configuration text or a configuration object")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(ConfigInput::Toml(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(ConfigInput::Toml(v))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Config::deserialize(de::value::MapAccessDeserializer::new(map))
                    .map(|config| ConfigInput::Object(Box::new(config)))
            }
        }

        deserializer.deserialize_any(ConfigVisitor)
    }
}

/// A document supplied in memory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentInput {
    /// Project-relative path with `/` separators.
    pub path: RelPath,
    /// Full text.
    pub text: String,
}

impl DocumentInput {
    /// The document as the engine expects it.
    #[must_use]
    pub fn into_source(self) -> SourceDocument {
        SourceDocument::new(self.path, self.text)
    }
}

/// A virtual project supplied in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkspaceInput {
    /// Configuration; the defaults when absent.
    pub config: Option<ConfigInput>,
    /// Documents to check.
    pub targets: Vec<DocumentInput>,
    /// Further documents that links may point to; not checked themselves.
    pub supporting: Vec<DocumentInput>,
    /// Paths of files that exist.
    pub files: Vec<RelPath>,
    /// Paths of directories that exist.
    pub directories: Vec<RelPath>,
    /// Paths known not to exist.
    pub missing: Vec<RelPath>,
    /// Directories whose children are completely known.
    pub listed: Vec<RelPath>,
    /// The current date; checks that depend on it are skipped when absent.
    pub today: Option<CalendarDate>,
}

impl WorkspaceInput {
    /// The linter for the configuration, and the workspace.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid configuration.
    pub fn into_parts(self) -> Result<(Linter, Workspace), ConfigError> {
        let linter = ConfigInput::linter(self.config)?;
        let mut workspace = Workspace::new();
        for document in self.targets {
            workspace.add_target(document.into_source());
        }
        for document in self.supporting {
            workspace.add_supporting_document(document.into_source());
        }
        for path in self.files {
            workspace.add_file(path);
        }
        for path in self.directories {
            workspace.add_directory(path);
        }
        for path in self.missing {
            workspace.add_missing(path);
        }
        for path in self.listed {
            workspace.mark_listed(path);
        }
        if let Some(today) = self.today {
            workspace.set_today(today);
        }
        Ok((linter, workspace))
    }
}
