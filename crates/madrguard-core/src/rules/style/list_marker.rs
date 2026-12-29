use std::collections::BTreeMap;

use crate::diagnostics::{Fix, Severity};
use crate::formats::madr::{ListItem, ListMarker};
use crate::rules::{
    Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, RuleOption, Sink,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG401",
        name: "list-marker",
        category: Category::Style,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Unordered lists must use the configured marker",
        description: "Reports unordered list items, at any nesting depth, whose marker differs from `style.list_marker`: `*` (default, the MADR convention), `-`, `+`, or `consistent` (the marker of the first item in the document). Ordered lists and list-like text in code blocks are ignored. The fix replaces the marker character. Note that in CommonMark, adjacent lists with different markers are separate lists; unifying the markers joins them. There is no fix if the replacement could turn a line into another element, such as `+ * -` into a thematic break.",
        rationale: "An asterisk is neutral, whereas a hyphen or a plus can be read as a judgement of the item (MADR decision 0011).",
        valid_example: "## Considered Options\n\n* PostgreSQL\n* MongoDB",
        invalid_example: "## Considered Options\n\n- PostgreSQL\n+ MongoDB",
        madrlint: &["MADR31"],
        fixable: true,
        requires_network: false,
        options: &[RuleOption {
            key: "style.list_marker",
            description: "`*` (default), `-`, `+` or `consistent`.",
        }],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    let bullets: Vec<Bullet<'_>> = md
        .list_items
        .iter()
        .filter_map(|item| match item.marker {
            ListMarker::Bullet(c) if !item.marker_span.is_empty() => Some((item, c)),
            _ => None,
        })
        .collect();
    let Some(&(_, first)) = bullets.first() else {
        return;
    };
    let text = ctx.source.text();
    let wanted = ctx.config.style.list_marker.marker().unwrap_or(first);
    let obstacles = obstacles(text, &md.list_items, &bullets, wanted);
    for (item, marker) in bullets {
        if marker == wanted {
            continue;
        }
        let finding = ctx.finding(
            item.marker_span,
            format!("list item uses `{marker}` as marker; expected `{wanted}`"),
        );
        let replace = format!("replace `{marker}` with `{wanted}`");
        sink.report(match obstacles.get(&item.list) {
            None => finding.help(replace).fix(Fix::replace(
                format!("use `{wanted}` as list marker"),
                item.marker_span,
                wanted.to_string(),
            )),
            Some(&(offset, obstacle)) => {
                let line = ctx.source.line_index().line_col(text, offset).line;
                finding.help(match obstacle {
                    Obstacle::Becomes(element) => format!(
                        "{replace} by hand: line {line} could become a {element}, so first add \
                         text to its last item or write its items on separate lines"
                    ),
                    Obstacle::UnknownMarker => format!(
                        "{replace} by hand in the whole list: the marker in line {line} is not \
                         recognized because of a tab before it; indent it with spaces instead"
                    ),
                })
            }
        });
    }
}

/// A bullet list item and its marker.
type Bullet<'a> = (&'a ListItem, char);

/// Why the markers of a list cannot be replaced automatically.
#[derive(Clone, Copy)]
enum Obstacle {
    /// A line could become this element.
    Becomes(&'static str),
    /// The parser did not locate the marker of an item.
    UnknownMarker,
}

/// The lists whose markers must not be replaced automatically, with the offset
/// of an item that prevents it.
///
/// This always applies to a whole list, because replacing only some of its
/// markers would split it. Since each fix can be applied alone, a line counts if
/// it changes its meaning with any of its markers replaced.
fn obstacles(
    text: &str,
    items: &[ListItem],
    bullets: &[Bullet<'_>],
    wanted: char,
) -> BTreeMap<usize, (usize, Obstacle)> {
    let is_blank = |c| matches!(c, ' ' | '\t');
    let mut lists = BTreeMap::new();
    // Markers with only blanks between them, such as those in `- * a`.
    let rows = bullets.chunk_by(|(a, _), (b, _)| {
        text.get(a.marker_span.end..b.marker_span.start)
            .is_some_and(|between| between.chars().all(is_blank))
    });
    for row in rows {
        let ([(first, _), ..], [.., (last, _)]) = (row, row) else {
            continue;
        };
        // Usually empty. Contains markers that the parser did not locate.
        let before = &text[..first.marker_span.start];
        let before = &before[before.trim_end_matches([' ', '\t', wanted]).len()..];
        let after = &text[last.marker_span.end..];
        // Stops early, because a line can contain very many rows.
        let is_other = |c| !is_blank(c) && !matches!(c, '*' | '-' | ':' | '|');
        let after = match after.find(is_other) {
            Some(end) if !after[end..].starts_with(['\r', '\n']) => continue,
            Some(end) => &after[..end],
            None => after,
        };
        let only = |chars: &[char]| after.chars().all(|c| is_blank(c) || chars.contains(&c));
        let count = |part: &str| part.matches(wanted).count();
        let element =
            if wanted != '+' && only(&[wanted]) && count(before) + row.len() + count(after) >= 3 {
                "thematic break"
            } else if wanted == '-' && after.contains('|') && only(&['-', ':', '|']) {
                // The delimiter row, if the line above has cells.
                "table"
            } else {
                continue;
            };
        for (item, _) in row {
            let obstacle = (item.marker_span.start, Obstacle::Becomes(element));
            lists.entry(item.list).or_insert(obstacle);
        }
    }
    for item in items {
        if item.marker != ListMarker::Ordered && item.marker_span.is_empty() {
            // The span begins too early, possibly on the line above.
            let start = item.marker_span.start;
            let blank = text[start..].len() - text[start..].trim_start().len();
            let obstacle = (start + blank, Obstacle::UnknownMarker);
            lists.entry(item.list).or_insert(obstacle);
        }
    }
    lists
}

#[cfg(test)]
mod tests {
    use crate::config::{Config, ListMarkerStyle};
    use crate::diagnostics::{Diagnostic, apply_fixes};
    use crate::resources::ResourceResults;
    use crate::rules::testing::{VALID_MADR, path, positions, run, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn valid() {
        assert!(run("MG401", VALID_MADR).is_empty());
        assert!(run("MG401", "1. one\n2. two\n").is_empty());
    }

    #[test]
    fn reports_nested_and_fixes_idempotently() {
        let text = "- a\n  + b\n    * c\n* d\n";
        let d = run("MG401", text);
        assert_eq!(positions(&d), vec![(1, 1), (2, 3)]);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(fixed.text, "* a\n  * b\n    * c\n* d\n");
        assert!(run("MG401", &fixed.text).is_empty());
    }

    #[test]
    fn code_blocks_and_thematic_breaks_are_ignored() {
        assert!(
            run(
                "MG401",
                "```\n- not a list\n```\n\n---\n\n    - indented code\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn list_in_blockquote() {
        assert_eq!(run("MG401", "> - quoted\n").len(), 1);
    }

    fn with_style(style: ListMarkerStyle, text: &str) -> usize {
        diagnostics(style, text).len()
    }

    #[test]
    fn configurable_styles() {
        assert_eq!(with_style(ListMarkerStyle::Dash, "- a\n- b\n"), 0);
        assert_eq!(with_style(ListMarkerStyle::Dash, "* a\n"), 1);
        assert_eq!(
            with_style(ListMarkerStyle::Consistent, "+ a\n+ b\n\n* c\n"),
            1
        );
        assert_eq!(with_style(ListMarkerStyle::Consistent, "- a\n  - b\n"), 0);
    }

    fn diagnostics(style: ListMarkerStyle, text: &str) -> Vec<Diagnostic> {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path("0001-x.md"), text));
        let mut config = Config::default();
        config.style.list_marker = style;
        run_workspace("MG401", &ws, config, &ResourceResults::disabled())
    }

    /// The lines of the findings with and without a fix.
    fn fixable(style: ListMarkerStyle, text: &str) -> (Vec<usize>, Vec<usize>) {
        let (with, without): (Vec<_>, Vec<_>) = diagnostics(style, text)
            .into_iter()
            .partition(|d| d.fix.is_some());
        let lines = |d: Vec<Diagnostic>| positions(&d).iter().map(|p| p.0).collect();
        (lines(with), lines(without))
    }

    #[test]
    fn no_fix_that_creates_a_thematic_break() {
        use ListMarkerStyle::{Asterisk, Consistent, Dash, Plus};
        for (style, text, findings) in [
            (Asterisk, "+ * -\n", 2),
            (Asterisk, "- * -\n", 2),
            (Asterisk, "+ + +\n", 3),
            (Asterisk, "+ - *\n", 2),
            (Asterisk, "+\t*  -\t\r\n", 2),
            (Asterisk, "1. > + * -", 2),
            (Asterisk, "+ ***\n", 1),
            (Asterisk, "f\n+ * -\rf\n", 2),
            (Dash, "+ ---\n", 1),
            (Dash, "+ * -\n", 2),
            (Consistent, "* a\n\n1. - + *\n", 2),
            // The parser does not locate the first marker of line 2.
            (Dash, "- \n\t- - *\n", 1),
        ] {
            let (with, without) = fixable(style, text);
            assert_eq!((with.len(), without.len()), (0, findings), "{text:?}");
        }
        for (style, text, findings) in [
            (Plus, "* - +\n", 2),
            (Asterisk, "+ - a\n", 2),
            (Asterisk, "+ -\n", 2),
            (Asterisk, "+ ---\n", 1),
            (Asterisk, "+ > - *\n", 2),
            (Asterisk, "+\n+\n+\n", 3),
        ] {
            let (with, without) = fixable(style, text);
            assert_eq!((with.len(), without.len()), (findings, 0), "{text:?}");
        }
        assert_eq!(
            diagnostics(Asterisk, "f\n\n+ * -\n")[0].help.as_deref(),
            Some(
                "replace `+` with `*` by hand: line 3 could become a thematic break, so first add \
                 text to its last item or write its items on separate lines"
            )
        );
    }

    #[test]
    fn no_fix_that_creates_a_table() {
        let text = "a|b\n+ |-\n";
        assert_eq!(fixable(ListMarkerStyle::Dash, text), (vec![], vec![2]));
        assert_eq!(fixable(ListMarkerStyle::Asterisk, text), (vec![2], vec![]));
        let text = "a|b\n+ | c\n";
        assert_eq!(fixable(ListMarkerStyle::Dash, text), (vec![2], vec![]));
    }

    #[test]
    fn a_list_is_fixed_as_a_whole_or_not_at_all() {
        // Line 2 prevents the fixes of its own list, but not of the others.
        let text = "- a\n- - -a\n- - *\n\nb\n\n- c\n  - d\n";
        let (with, without) = fixable(ListMarkerStyle::Asterisk, text);
        assert_eq!((with, without), (vec![2, 7, 8], vec![1, 2, 3, 3]));

        // The marker after the tab is not located, and so not reported.
        let text = "* a\n   - b\n\t- c\n";
        assert_eq!(fixable(ListMarkerStyle::Asterisk, text), (vec![], vec![2]));
        assert_eq!(
            diagnostics(ListMarkerStyle::Asterisk, text)[0]
                .help
                .as_deref(),
            Some(
                "replace `-` with `*` by hand in the whole list: the marker in line 3 is not \
                 recognized because of a tab before it; indent it with spaces instead"
            )
        );
    }

    #[test]
    fn crlf_fix() {
        let text = "- a\r\n- b\r\n";
        let d = run("MG401", text);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(fixed.text, "* a\r\n* b\r\n");
    }
}
