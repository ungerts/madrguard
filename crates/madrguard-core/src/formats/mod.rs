//! Format detection and format-specific parsers.
//!
//! Every supported format turns a [`SourceDocument`] into a [`ParsedDocument`]:
//! a format-independent [`Adr`] plus format-specific `FormatSyntax` that
//! format-specific rules may inspect. Adding a format means adding a variant
//! to [`InputFormat`] and `FormatSyntax`, a parser module, and a branch in
//! [`parse`]; semantic rules keep working on [`Adr`] unchanged.

pub(crate) mod madr;
pub(crate) mod metadata;
pub(crate) mod yadr;
pub(crate) mod yaml;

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
    /// YAML Architectural Decision Records (<https://github.com/adr/yadr>).
    Yadr,
}

impl InputFormat {
    /// All formats the core can parse.
    pub const ALL: &'static [InputFormat] = &[InputFormat::Madr, InputFormat::Yadr];

    /// Stable identifier, used in configuration and output.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            InputFormat::Madr => "madr",
            InputFormat::Yadr => "yadr",
        }
    }

    /// File extensions (lowercase, without dot) of the format; the first one
    /// is the conventional one.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            InputFormat::Madr => &["md", "markdown"],
            InputFormat::Yadr => &["yaml", "yml"],
        }
    }

    /// The format a file extension belongs to (case-insensitive).
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|format| {
            format
                .extensions()
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    }

    /// Whether `path` has an extension of this format.
    #[must_use]
    pub fn matches_path(self, path: &crate::source::RelPath) -> bool {
        path.extension().and_then(Self::from_extension) == Some(self)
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
    /// A YAML file while YADR is not enabled. YAML files are only treated as
    /// ADRs when the configuration opts in (`files.formats`), so that
    /// arbitrary YAML files are never mistaken for ADRs.
    #[error(
        "YAML files are only analyzed as YADR documents when enabled; add \"yadr\" to `files.formats` in madrguard.toml"
    )]
    YadrNotEnabled,
    /// A Markdown file while MADR is not enabled.
    #[error("Markdown files are not analyzed because \"madr\" is not in `files.formats`")]
    MadrNotEnabled,
    /// Any other extension.
    #[error(
        "unsupported file type `{0}`; only Markdown (.md, .markdown) and YADR (.yaml, .yml) ADRs can be analyzed"
    )]
    Unknown(String),
}

impl UnsupportedFormat {
    /// The error for a recognized format that is not enabled.
    #[must_use]
    pub fn not_enabled(format: InputFormat) -> Self {
        match format {
            InputFormat::Madr => UnsupportedFormat::MadrNotEnabled,
            InputFormat::Yadr => UnsupportedFormat::YadrNotEnabled,
        }
    }
}

/// Determines the input format from a document's file name.
///
/// Detection is by extension only. Content sniffing is avoided on purpose.
/// Whether a detected format is analyzed is decided by the configuration
/// (`files.formats`); see [`detect_enabled`].
///
/// # Errors
///
/// Returns [`UnsupportedFormat::Unknown`] for unknown extensions.
pub(crate) fn detect(document: &SourceDocument) -> Result<InputFormat, UnsupportedFormat> {
    match document.path().extension() {
        Some(extension) => InputFormat::from_extension(extension)
            .ok_or_else(|| UnsupportedFormat::Unknown(format!(".{extension}"))),
        None => Err(UnsupportedFormat::Unknown("(no extension)".to_owned())),
    }
}

/// Determines the input format from a document's file name and rejects formats
/// that are not in `enabled` ([`FilesConfig::formats`]).
///
/// Only the extension counts, not the content.
///
/// [`FilesConfig::formats`]: crate::config::FilesConfig::formats
///
/// # Errors
///
/// Returns [`UnsupportedFormat`] for unknown extensions and for formats that
/// are not enabled.
pub fn detect_enabled(
    document: &SourceDocument,
    enabled: &[InputFormat],
) -> Result<InputFormat, UnsupportedFormat> {
    let format = detect(document)?;
    if enabled.contains(&format) {
        Ok(format)
    } else {
        Err(UnsupportedFormat::not_enabled(format))
    }
}

/// Format-specific syntax retained for format-specific rules.
#[derive(Debug, Clone)]
pub(crate) enum FormatSyntax {
    /// Markdown structure of a MADR document.
    Markdown(Box<madr::MarkdownSyntax>),
    /// YAML structure of a YADR document.
    Yaml(yadr::YadrSyntax),
}

/// The result of parsing one document: semantics plus syntax.
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    /// Detected format.
    pub format: InputFormat,
    /// Normalized, format-independent ADR content.
    pub adr: Adr,
    /// Format-specific syntax information.
    pub(crate) syntax: FormatSyntax,
    /// Whether `adr` reflects the whole document. `false` when the content
    /// could not be read at all (for example a YADR document with a YAML
    /// syntax error): absent elements are then unknown, not missing, and
    /// format-independent rules are skipped.
    pub complete: bool,
}

impl ParsedDocument {
    /// Markdown syntax, if the document is a Markdown document.
    #[must_use]
    pub(crate) fn markdown(&self) -> Option<&madr::MarkdownSyntax> {
        match &self.syntax {
            FormatSyntax::Markdown(md) => Some(md.as_ref()),
            FormatSyntax::Yaml(_) => None,
        }
    }

    /// YADR syntax, if the document is a YADR document.
    #[must_use]
    pub(crate) fn yadr(&self) -> Option<&yadr::YadrSyntax> {
        match &self.syntax {
            FormatSyntax::Yaml(yaml) => Some(yaml),
            FormatSyntax::Markdown(_) => None,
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
        InputFormat::Yadr => yadr::parse(document),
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
    fn yaml_is_yadr_only_when_enabled() {
        assert_eq!(detect(&doc("adr/0001-x.yaml")), Ok(InputFormat::Yadr));
        assert_eq!(detect(&doc("adr/0001-x.YML")), Ok(InputFormat::Yadr));
        assert_eq!(
            detect_enabled(&doc("adr/0001-x.yaml"), &[InputFormat::Madr]),
            Err(UnsupportedFormat::YadrNotEnabled)
        );
        assert_eq!(
            detect_enabled(&doc("adr/0001-x.yaml"), InputFormat::ALL),
            Ok(InputFormat::Yadr)
        );
        assert_eq!(
            detect_enabled(&doc("adr/0001-x.md"), &[InputFormat::Yadr]),
            Err(UnsupportedFormat::MadrNotEnabled)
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
