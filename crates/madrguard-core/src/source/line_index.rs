use serde::{Deserialize, Serialize};

use super::Span;

/// A 1-based line and column position.
///
/// `column` counts Unicode scalar values (characters), not bytes, so that a
/// position is meaningful to humans and editors regardless of encoding width.
/// A `\r` that belongs to a CRLF line ending is never part of a column count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LineCol {
    /// 1-based line number.
    pub line: usize,
    /// 1-based column, counted in characters.
    pub column: usize,
}

/// Precomputed line starts for converting byte offsets to [`LineCol`]s.
///
/// Handles LF and CRLF line endings. A lone `\r` is not treated as a line
/// break, matching CommonMark's treatment closely enough for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    line_starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    /// Builds an index for `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (offset, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(offset + 1);
            }
        }
        Self {
            line_starts,
            len: text.len(),
        }
    }

    /// Number of lines (an empty text has one empty line).
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Byte offset at which the given 1-based line starts.
    #[must_use]
    pub fn line_start(&self, line: usize) -> Option<usize> {
        self.line_starts.get(line.checked_sub(1)?).copied()
    }

    /// The span of a 1-based line, excluding its line terminator (`\n` or `\r\n`).
    #[must_use]
    pub fn line_span(&self, text: &str, line: usize) -> Option<Span> {
        let start = self.line_start(line)?;
        let mut end = self.line_starts.get(line).map_or(self.len, |next| next - 1);
        if end > start && text.as_bytes().get(end - 1) == Some(&b'\r') {
            end -= 1;
        }
        Some(Span::new(start, end))
    }

    /// Converts a byte offset to a line/column position.
    ///
    /// Offsets past the end of the text are clamped to the end. Offsets inside
    /// a multi-byte character resolve to that character's column.
    #[must_use]
    pub fn line_col(&self, text: &str, offset: usize) -> LineCol {
        let offset = offset.min(self.len);
        let line_idx = match self.line_starts.binary_search(&offset) {
            Ok(idx) => idx,
            Err(idx) => idx - 1,
        };
        let line_start = self.line_starts[line_idx];
        let prefix = text.get(line_start..offset).map_or_else(
            || {
                // Offset is not on a char boundary: count chars up to the boundary below it.
                let mut boundary = offset;
                while boundary > line_start && !text.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                &text[line_start..boundary]
            },
            |s| s,
        );
        let column = prefix.chars().filter(|c| *c != '\r').count() + 1;
        LineCol {
            line: line_idx + 1,
            column,
        }
    }

    /// Converts a 1-based line and 0-based character column into a byte offset.
    ///
    /// Used to map positions reported by parsers that count characters.
    #[must_use]
    pub fn offset_of(&self, text: &str, line: usize, char_column: usize) -> Option<usize> {
        let start = self.line_start(line)?;
        let rest = &text[start..];
        let mut chars = rest.char_indices();
        let mut offset = start;
        for _ in 0..char_column {
            match chars.next() {
                Some((_, '\n')) | None => return Some(offset),
                Some((idx, c)) => offset = start + idx + c.len_utf8(),
            }
        }
        Some(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lf_positions() {
        let text = "ab\ncd\n";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_col(text, 0), LineCol { line: 1, column: 1 });
        assert_eq!(idx.line_col(text, 3), LineCol { line: 2, column: 1 });
        assert_eq!(idx.line_col(text, 4), LineCol { line: 2, column: 2 });
        assert_eq!(idx.line_count(), 3);
    }

    #[test]
    fn crlf_positions_and_line_spans() {
        let text = "ab\r\ncd\r\n";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_col(text, 4), LineCol { line: 2, column: 1 });
        assert_eq!(idx.line_span(text, 1), Some(Span::new(0, 2)));
        assert_eq!(idx.line_span(text, 2), Some(Span::new(4, 6)));
        // The CR itself maps to the end of the line content.
        assert_eq!(idx.line_col(text, 2), LineCol { line: 1, column: 3 });
    }

    #[test]
    fn utf8_columns_count_characters() {
        let text = "äöü x";
        let idx = LineIndex::new(text);
        let x = text.find('x').unwrap_or_default();
        assert_eq!(idx.line_col(text, x), LineCol { line: 1, column: 5 });
        // Inside a multi-byte character.
        assert_eq!(idx.line_col(text, 1), LineCol { line: 1, column: 1 });
    }

    #[test]
    fn offset_of_counts_characters() {
        let text = "ä: b\nc";
        let idx = LineIndex::new(text);
        assert_eq!(idx.offset_of(text, 1, 1), Some(2));
        assert_eq!(idx.offset_of(text, 2, 0), Some(6));
        assert_eq!(idx.offset_of(text, 3, 0), None);
    }

    #[test]
    fn last_line_without_newline() {
        let text = "a\nbc";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_span(text, 2), Some(Span::new(2, 4)));
        assert_eq!(idx.line_col(text, 99), LineCol { line: 2, column: 3 });
    }
}
