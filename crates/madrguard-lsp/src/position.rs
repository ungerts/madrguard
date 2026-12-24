//! Conversion of byte offsets to protocol positions.

use lsp_types::{Position, PositionEncodingKind, Range};
use madrguard_core::Span;

/// The unit in which columns are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Bytes, if the client offers it.
    Utf8,
    /// UTF-16 code units, the default every client supports.
    Utf16,
}

impl Encoding {
    /// Chooses from the encodings a client offers.
    pub fn negotiate(offered: Option<&[PositionEncodingKind]>) -> Self {
        if offered.is_some_and(|o| o.contains(&PositionEncodingKind::UTF8)) {
            Encoding::Utf8
        } else {
            Encoding::Utf16
        }
    }

    /// The protocol's name of the encoding.
    pub fn kind(self) -> PositionEncodingKind {
        match self {
            Encoding::Utf8 => PositionEncodingKind::UTF8,
            Encoding::Utf16 => PositionEncodingKind::UTF16,
        }
    }
}

/// Converts offsets of one text.
///
/// The protocol ends lines at `\n`, `\r\n` and a lone `\r`. The core's
/// `LineIndex` ignores a lone `\r`, so its line numbers cannot be used here.
#[derive(Debug)]
pub struct PositionMap<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
    encoding: Encoding,
}

impl<'a> PositionMap<'a> {
    pub fn new(text: &'a str, encoding: Encoding) -> Self {
        let bytes = text.as_bytes();
        let ends_line = |i: usize| match bytes[i] {
            b'\n' => true,
            b'\r' => bytes.get(i + 1) != Some(&b'\n'),
            _ => false,
        };
        let line_starts = std::iter::once(0)
            .chain((0..bytes.len()).filter(|i| ends_line(*i)).map(|i| i + 1))
            .collect();
        Self {
            text,
            line_starts,
            encoding,
        }
    }

    /// The position of a byte offset. Offsets past the end, or inside a
    /// character, move back to the nearest valid one.
    pub fn position(&self, offset: usize) -> Position {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.line_starts.partition_point(|start| *start <= offset) - 1;
        // A position cannot point between `\r` and `\n`.
        let prefix = self.text[self.line_starts[line]..offset].trim_end_matches('\r');
        let column = match self.encoding {
            Encoding::Utf8 => prefix.len(),
            Encoding::Utf16 => prefix.encode_utf16().count(),
        };
        Position::new(to_u32(line), to_u32(column))
    }

    /// The range of a span.
    pub fn range(&self, span: Span) -> Range {
        Range::new(self.position(span.start), self.position(span.end))
    }

    /// The first line, where findings about a whole file are shown.
    pub fn first_line(&self) -> Range {
        let end = self.text.find(['\r', '\n']).unwrap_or(self.text.len());
        self.range(Span::new(0, end))
    }
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, encoding: Encoding, offset: usize) -> (u32, u32) {
        let p = PositionMap::new(text, encoding).position(offset);
        (p.line, p.character)
    }

    #[test]
    fn counts_code_units_of_the_negotiated_encoding() {
        let text = "a\nä😀x";
        let x = text.find('x').expect("x");
        assert_eq!(at(text, Encoding::Utf16, x), (1, 3));
        assert_eq!(at(text, Encoding::Utf8, x), (1, 6));
        // Inside the emoji.
        assert_eq!(at(text, Encoding::Utf16, x - 1), (1, 1));
    }

    #[test]
    fn recognizes_all_line_endings() {
        let text = "a\r\nb\rc\nd";
        for (needle, line) in [('a', 0), ('b', 1), ('c', 2), ('d', 3)] {
            let offset = text.find(needle).expect("present");
            assert_eq!(at(text, Encoding::Utf16, offset), (line, 0), "{needle}");
        }
        // Between `\r` and `\n`, and past the end.
        assert_eq!(at(text, Encoding::Utf16, 2), (0, 1));
        assert_eq!(at(text, Encoding::Utf16, 99), (3, 1));
        assert_eq!(at("", Encoding::Utf16, 0), (0, 0));
        assert_eq!(at("a\n", Encoding::Utf16, 2), (1, 0));
    }

    #[test]
    fn first_line_excludes_the_line_ending() {
        let map = PositionMap::new("# Ü\r\ntext", Encoding::Utf16);
        let expected = Range::new(Position::new(0, 0), Position::new(0, 3));
        assert_eq!(map.first_line(), expected);
    }

    #[test]
    fn prefers_utf8_only_when_offered() {
        let offered = [PositionEncodingKind::UTF16, PositionEncodingKind::UTF8];
        assert_eq!(Encoding::negotiate(Some(&offered)), Encoding::Utf8);
        assert_eq!(Encoding::negotiate(Some(&offered[..1])), Encoding::Utf16);
        assert_eq!(Encoding::negotiate(None), Encoding::Utf16);
    }
}
