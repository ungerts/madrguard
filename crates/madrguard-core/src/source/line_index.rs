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
    /// Characters before every multiple of [`BLOCK`], so that conversions in
    /// very long lines need not count from the start of the line.
    blocks: Vec<Count>,
}

/// Distance in bytes between two entries of [`LineIndex::blocks`].
const BLOCK: usize = 256;

/// Numbers of characters and, among them, of `\r`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Count {
    chars: usize,
    returns: usize,
}

impl Count {
    fn add(&mut self, byte: u8) {
        // Continuation bytes do not start a character.
        self.chars += usize::from(byte & 0xC0 != 0x80);
        self.returns += usize::from(byte == b'\r');
    }
}

impl LineIndex {
    /// Builds an index for `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        let mut blocks = Vec::with_capacity(text.len() / BLOCK + 1);
        let mut count = Count::default();
        for (offset, byte) in text.bytes().enumerate() {
            if offset % BLOCK == 0 {
                blocks.push(count);
            }
            count.add(byte);
            if byte == b'\n' {
                line_starts.push(offset + 1);
            }
        }
        Self {
            line_starts,
            len: text.len(),
            blocks,
        }
    }

    /// Counts the characters that start before `offset`.
    fn count_before(&self, text: &str, offset: usize) -> Count {
        let block = (offset / BLOCK).min(self.blocks.len().saturating_sub(1));
        let mut count = self.blocks.get(block).copied().unwrap_or_default();
        for byte in &text.as_bytes()[block * BLOCK..offset] {
            count.add(*byte);
        }
        count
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
        // Within a character, count up to the boundary below the offset.
        let mut boundary = offset;
        while !text.is_char_boundary(boundary) {
            boundary -= 1;
        }
        let start = self.count_before(text, line_start);
        let end = self.count_before(text, boundary);
        let column = (end.chars - start.chars) - (end.returns - start.returns) + 1;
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
        let end = self.line_starts.get(line).map_or(self.len, |next| next - 1);
        // Number of characters before the wanted one, from the start of the text.
        let wanted = self
            .count_before(text, start)
            .chars
            .checked_add(char_column)?;
        if wanted >= self.count_before(text, end).chars {
            return Some(end);
        }
        let block = self
            .blocks
            .partition_point(|count| count.chars <= wanted)
            .saturating_sub(1);
        let mut chars = self.blocks[block].chars;
        for (index, byte) in text.as_bytes()[block * BLOCK..].iter().enumerate() {
            if byte & 0xC0 != 0x80 {
                if chars == wanted {
                    return Some(block * BLOCK + index);
                }
                chars += 1;
            }
        }
        Some(end)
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

    #[test]
    fn long_lines_match_counting_from_the_start() {
        let line = "aä€😀\rb".repeat(200);
        let text = format!("x\r\n{line}\r\n{line}");
        let index = LineIndex::new(&text);
        for (number, start) in [(2, 3), (3, 3 + line.len() + 2)] {
            for (column, (at, _)) in line.char_indices().enumerate() {
                let offset = start + at;
                assert_eq!(index.offset_of(&text, number, column), Some(offset));
                let returns = line[..at].matches('\r').count();
                let expected = LineCol {
                    line: number,
                    column: column - returns + 1,
                };
                assert_eq!(index.line_col(&text, offset), expected);
            }
        }
        // Beyond the end of a line, the end counts.
        let end = 3 + line.len() + 1;
        assert_eq!(index.offset_of(&text, 2, 100_000), Some(end));
        assert_eq!(index.offset_of(&text, 3, 100_000), Some(text.len()));
        assert_eq!(LineIndex::new("").offset_of("", 1, 3), Some(0));
    }
}
