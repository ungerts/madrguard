//! Format detection and format-specific parsers.
//!
//! Every supported format turns a [`SourceDocument`] into a [`ParsedDocument`]:
//! a format-independent [`Adr`] plus format-specific [`FormatSyntax`] that
//! format-specific rules may inspect. Adding a format (for example YADR) means
//! adding a variant to [`InputFormat`] and [`FormatSyntax`], a parser module,
//! and a branch in [`parse`]; semantic rules keep working on [`Adr`] unchanged.

pub mod madr;
pub mod yaml;

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::Adr;
use crate::source::SourceDocument;

/// An ADR input format understood by the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum InputFormat {
    /// Markdown Architectural Decision Records.
    Madr,
}

impl InputFormat {
    /// All formats the core can parse today.
    pub const ALL: &'static [InputFormat] = &[InputFormat::Madr];

    /// Stable identifier, used in configuration and output.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            InputFormat::Madr => "madr",
        }
    }
}

impl fmt::Display for InputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A document whose format cannot be analyzed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UnsupportedFormat {
    /// A YAML file. It might be a YADR document, which is not supported yet;
    /// it is deliberately not guessed to be one.
    #[error("YAML input is not supported yet (YADR support is planned); the file was not analyzed")]
    Yaml,
    /// Any other extension.
    #[error("unsupported file type `{0}`; only Markdown (.md, .markdown) ADRs can be analyzed")]
    Unknown(String),
}

/// Determines the input format from a document's file name.
///
/// Detection is by extension only. Content sniffing is avoided on purpose,
/// so that arbitrary YAML configuration files are never mistaken for ADRs.
///
/// # Errors
///
/// Returns [`UnsupportedFormat`] for anything that is not Markdown.
pub fn detect(document: &SourceDocument) -> Result<InputFormat, UnsupportedFormat> {
    match document
        .path()
        .extension()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("md" | "markdown") => Ok(InputFormat::Madr),
        Some("yaml" | "yml") => Err(UnsupportedFormat::Yaml),
        Some(other) => Err(UnsupportedFormat::Unknown(format!(".{other}"))),
        None => Err(UnsupportedFormat::Unknown("(no extension)".to_owned())),
    }
}

/// Format-specific syntax retained for format-specific rules.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum FormatSyntax {
    /// Markdown structure of a MADR document.
    Markdown(madr::MarkdownSyntax),
}

/// The result of parsing one document: semantics plus syntax.
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    /// Detected format.
    pub format: InputFormat,
    /// Normalized, format-independent ADR content.
    pub adr: Adr,
    /// Format-specific syntax information.
    pub syntax: FormatSyntax,
}

impl ParsedDocument {
    /// Markdown syntax, if the document is a Markdown document.
    #[must_use]
    pub fn markdown(&self) -> Option<&madr::MarkdownSyntax> {
        match &self.syntax {
            FormatSyntax::Markdown(md) => Some(md),
        }
    }
}

/// Parses a document in the given format. Parsing never fails: malformed
/// input is represented in the syntax (for example as a YAML error) and
/// reported by rules.
#[must_use]
pub fn parse(document: &SourceDocument, format: InputFormat) -> ParsedDocument {
    match format {
        InputFormat::Madr => madr::parse(document),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::RelPath;

    fn doc(path: &str) -> SourceDocument {
        SourceDocument::new(RelPath::new(path).expect("path"), "")
    }

    #[test]
    fn detects_markdown_case_insensitively() {
        assert_eq!(detect(&doc("a/0001-x.MD")), Ok(InputFormat::Madr));
        assert_eq!(detect(&doc("x.markdown")), Ok(InputFormat::Madr));
    }

    #[test]
    fn yaml_is_reported_not_guessed() {
        assert_eq!(
            detect(&doc("adr/0001-x.yaml")),
            Err(UnsupportedFormat::Yaml)
        );
        assert!(matches!(
            detect(&doc("x.txt")),
            Err(UnsupportedFormat::Unknown(_))
        ));
        assert!(matches!(
            detect(&doc("Makefile")),
            Err(UnsupportedFormat::Unknown(_))
        ));
    }
}
