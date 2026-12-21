use serde::{Deserialize, Serialize};

/// A half-open range of UTF-8 byte offsets (`start..end`) into a source text.
///
/// Spans are the internal currency for source locations. They are converted
/// to line/column positions only when a diagnostic is rendered, using a
/// [`LineIndex`](super::LineIndex).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Span {
    /// Inclusive start offset in bytes.
    pub start: usize,
    /// Exclusive end offset in bytes.
    pub end: usize,
}

impl Span {
    /// Creates a span. If `end < start`, the span is collapsed to `start`.
    #[must_use]
    pub fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end: end.max(start),
        }
    }

    /// Creates an empty span at `offset`.
    #[must_use]
    pub fn empty(offset: usize) -> Self {
        Self::new(offset, offset)
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    /// Whether the span covers no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Shifts both offsets by `delta` bytes.
    #[must_use]
    pub fn shifted(self, delta: usize) -> Self {
        Self::new(self.start + delta, self.end + delta)
    }

    /// Smallest span covering both `self` and `other`.
    #[must_use]
    pub fn cover(self, other: Span) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// Whether the two spans share at least one byte.
    #[must_use]
    pub fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Whether `offset` lies inside the span.
    #[must_use]
    pub fn contains(&self, offset: usize) -> bool {
        self.start <= offset && offset < self.end
    }

    /// Returns the covered text, or `None` if the span is out of bounds or
    /// does not fall on character boundaries.
    #[must_use]
    pub fn slice<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.start..self.end)
    }
}

impl From<std::ops::Range<usize>> for Span {
    fn from(range: std::ops::Range<usize>) -> Self {
        Self::new(range.start, range.end)
    }
}

/// A value together with the span it was derived from.
///
/// Used throughout the normalized ADR model to keep source provenance, so
/// that a diagnostic about a semantic field still points at the original text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spanned<T> {
    /// The value.
    pub value: T,
    /// Where the value came from in the original document.
    pub span: Span,
}

impl<T> Spanned<T> {
    /// Wraps a value with its span.
    #[must_use]
    pub fn new(value: T, span: Span) -> Self {
        Self { value, span }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_collapses_inverted_range() {
        assert_eq!(Span::new(5, 3), Span::new(5, 5));
    }

    #[test]
    fn overlap_is_half_open() {
        assert!(!Span::new(0, 3).overlaps(&Span::new(3, 5)));
        assert!(Span::new(0, 4).overlaps(&Span::new(3, 5)));
        assert!(Span::empty(3).overlaps(&Span::new(0, 5)));
        assert!(!Span::empty(5).overlaps(&Span::new(0, 5)));
    }

    #[test]
    fn slice_respects_char_boundaries() {
        let text = "aé";
        assert_eq!(Span::new(1, 3).slice(text), Some("é"));
        assert_eq!(Span::new(1, 2).slice(text), None);
    }
}
