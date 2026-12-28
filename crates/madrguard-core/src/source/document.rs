use std::sync::Arc;

use super::{LineCol, LineIndex, RelPath, Span};

/// An in-memory source document.
///
/// The core never reads files itself; callers (the CLI, tests, the
/// WebAssembly bindings) construct `SourceDocument`s from whatever storage
/// they use. The path is project-relative and is used for format detection,
/// relative link resolution and diagnostics.
///
/// A document can also have no known path, for example text from standard
/// input ([`SourceDocument::without_path`]). Its `path()` is then only a
/// label for reports; facts about the document's name or location come from
/// [`SourceDocument::known_path`].
#[derive(Debug, Clone)]
pub struct SourceDocument {
    path: RelPath,
    path_known: bool,
    text: Arc<str>,
    line_index: Arc<LineIndex>,
}

impl SourceDocument {
    /// Creates a document. A leading UTF-8 byte order mark is kept in the
    /// text (so spans stay faithful to the input) but ignored by parsers.
    #[must_use]
    pub fn new(path: RelPath, text: impl Into<Arc<str>>) -> Self {
        let text = text.into();
        let line_index = Arc::new(LineIndex::new(&text));
        Self {
            path,
            path_known: true,
            text,
            line_index,
        }
    }

    /// Creates a document whose path is unknown. Checks that depend on the
    /// path are reported as skipped.
    ///
    /// `label` identifies the document in reports, and its extension states
    /// the format, for example `stdin.md`. It says nothing about the project:
    /// a file of the same path is a different document.
    #[must_use]
    pub fn without_path(label: RelPath, text: impl Into<Arc<str>>) -> Self {
        Self {
            path_known: false,
            ..Self::new(label, text)
        }
    }

    /// Project-relative path or, if that is unknown, the label. Identifies the
    /// document in reports.
    #[must_use]
    pub fn path(&self) -> &RelPath {
        &self.path
    }

    /// Project-relative path, `None` if it is unknown.
    #[must_use]
    pub fn known_path(&self) -> Option<&RelPath> {
        self.path_known.then_some(&self.path)
    }

    /// Full source text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Line index for offset conversion.
    #[must_use]
    pub fn line_index(&self) -> &LineIndex {
        &self.line_index
    }

    /// Converts a byte offset to a line/column position.
    #[must_use]
    pub fn line_col(&self, offset: usize) -> LineCol {
        self.line_index.line_col(&self.text, offset)
    }

    /// Text covered by `span`, or an empty string when out of bounds.
    #[must_use]
    pub fn slice(&self, span: Span) -> &str {
        span.slice(&self.text).unwrap_or("")
    }
}
