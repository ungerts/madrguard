use serde::{Deserialize, Serialize};

use crate::source::Span;

/// Replacement of one byte range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    /// Range to replace (may be empty for an insertion).
    pub span: Span,
    /// Replacement text.
    pub replacement: String,
}

/// A safe automatic fix consisting of one or more non-overlapping edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    /// What the fix does.
    pub description: String,
    /// Edits; applied together or not at all.
    pub edits: Vec<TextEdit>,
}

impl Fix {
    /// A fix with a single edit.
    #[must_use]
    pub fn replace(
        description: impl Into<String>,
        span: Span,
        replacement: impl Into<String>,
    ) -> Self {
        Self {
            description: description.into(),
            edits: vec![TextEdit {
                span,
                replacement: replacement.into(),
            }],
        }
    }
}

/// Outcome of [`apply_fixes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixResult {
    /// The edited text.
    pub text: String,
    /// Number of fixes applied.
    pub applied: usize,
    /// Number of fixes skipped because they overlapped an applied fix or
    /// were out of bounds. Re-running analysis will report them again.
    pub skipped: usize,
}

/// Edits chosen by [`select_edits`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectedEdits<'a> {
    /// Edits of the accepted fixes, in text order and without overlaps.
    pub edits: Vec<&'a TextEdit>,
    /// Number of fixes accepted.
    pub applied: usize,
    /// Number of fixes skipped because they overlapped an accepted fix or
    /// were out of bounds.
    pub skipped: usize,
}

/// Chooses the fixes that can be applied to `text` together.
///
/// Fixes are considered in order of their first edit. A fix is accepted only
/// if all of its edits are within bounds, on character boundaries, and do not
/// overlap edits that have already been accepted; otherwise it is skipped as a
/// whole.
#[must_use]
pub fn select_edits<'a>(text: &str, fixes: impl IntoIterator<Item = &'a Fix>) -> SelectedEdits<'a> {
    let mut fixes: Vec<&Fix> = fixes.into_iter().filter(|f| !f.edits.is_empty()).collect();
    fixes.sort_by_key(|f| f.edits.iter().map(|e| e.span).min());

    let mut accepted: Vec<&TextEdit> = Vec::new();
    let mut applied = 0;
    let mut skipped = 0;
    'fixes: for fix in fixes {
        for (i, edit) in fix.edits.iter().enumerate() {
            let valid = edit.span.end <= text.len()
                && text.is_char_boundary(edit.span.start)
                && text.is_char_boundary(edit.span.end);
            // Insertions at the same position as another edit are ambiguous
            // in order and therefore treated as conflicts.
            let conflicts = accepted
                .iter()
                .copied()
                .chain(fix.edits[..i].iter())
                .any(|other| {
                    edit.span.overlaps(&other.span)
                        || (edit.span.start == other.span.start
                            && (edit.span.is_empty() || other.span.is_empty()))
                });
            if !valid || conflicts {
                skipped += 1;
                continue 'fixes;
            }
        }
        accepted.extend(fix.edits.iter());
        applied += 1;
    }

    accepted.sort_by_key(|e| (e.span.start, e.span.end));
    SelectedEdits {
        edits: accepted,
        applied,
        skipped,
    }
}

/// Applies fixes to `text`, as far as they can be applied together (see
/// [`select_edits`]). The function is pure; callers should re-run analysis
/// afterwards.
#[must_use]
pub fn apply_fixes<'a>(text: &str, fixes: impl IntoIterator<Item = &'a Fix>) -> FixResult {
    let SelectedEdits {
        edits,
        applied,
        skipped,
    } = select_edits(text, fixes);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in edits {
        out.push_str(&text[cursor..edit.span.start]);
        out.push_str(&edit.replacement);
        cursor = edit.span.end;
    }
    out.push_str(&text[cursor..]);
    FixResult {
        text: out,
        applied,
        skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_non_overlapping_fixes_in_any_order() {
        let text = "- a\n- b\n";
        let f1 = Fix::replace("m", Span::new(4, 5), "*");
        let f2 = Fix::replace("m", Span::new(0, 1), "*");
        let result = apply_fixes(text, [&f1, &f2]);
        assert_eq!(result.text, "* a\n* b\n");
        assert_eq!((result.applied, result.skipped), (2, 0));
    }

    #[test]
    fn skips_overlapping_fix_entirely() {
        let text = "abcdef";
        let f1 = Fix::replace("x", Span::new(1, 4), "X");
        let f2 = Fix {
            description: "y".into(),
            edits: vec![
                TextEdit {
                    span: Span::new(0, 1),
                    replacement: "Y".into(),
                },
                TextEdit {
                    span: Span::new(3, 5),
                    replacement: "Z".into(),
                },
            ],
        };
        let result = apply_fixes(text, [&f2, &f1]);
        // f2 sorts first (starts at 0) and wins; f1 overlaps it and is skipped.
        assert_eq!(result.text, "YbcZf");
        assert_eq!((result.applied, result.skipped), (1, 1));
    }

    #[test]
    fn rejects_out_of_bounds_and_non_boundary_edits() {
        let text = "é";
        let bad1 = Fix::replace("x", Span::new(1, 2), "e");
        let bad2 = Fix::replace("x", Span::new(0, 9), "e");
        let result = apply_fixes(text, [&bad1, &bad2]);
        assert_eq!(result.text, "é");
        assert_eq!(result.skipped, 2);
    }

    #[test]
    fn identical_insertions_are_not_duplicated() {
        let f = Fix::replace("ins", Span::empty(0), "x");
        let result = apply_fixes("a", [&f, &f.clone()]);
        assert_eq!(result.text, "xa");
    }
}
