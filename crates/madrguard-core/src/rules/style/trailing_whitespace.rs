use crate::diagnostics::{Fix, Severity};
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG402",
        name: "trailing-whitespace",
        category: Category::Style,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Markdown lines must not end with unnecessary whitespace",
        description: "Reports spaces and tabs at the end of lines in the Markdown body. Trailing whitespace that forms a hard line break (two or more spaces before a line end inside a paragraph) and whitespace inside code blocks are content and are not reported. Front matter is checked by MG203. The fix removes the whitespace. There is no fix if removing it could change the meaning of the text, for example after a backslash, which would become a hard line break.",
        rationale: "Trailing whitespace is invisible noise that causes spurious diffs.",
        valid_example: "## Context and Problem Statement\n\nOrders must survive a restart.",
        invalid_example: "## Context and Problem Statement \n\nOrders must survive a restart.\t",
        madrlint: &[],
        fixable: true,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    let text = ctx.source.text();
    let index = ctx.source.line_index();
    let has_link_definitions = text.contains("]:");
    for line in 1..=index.line_count() {
        let Some(span) = index.line_span(text, line) else {
            continue;
        };
        if span.start < md.body.start {
            continue;
        }
        let content = &text[span.start..span.end];
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() == content.len() {
            continue;
        }
        let ws = Span::new(span.start + trimmed.len(), span.end);
        if md.in_code_block(ws.start) || md.hard_breaks.iter().any(|b| b.overlaps(&ws)) {
            continue;
        }
        let in_heading = || {
            let next = md.headings.partition_point(|h| h.span.start < ws.start);
            next > 0 && ws.start <= md.headings[next - 1].span.end
        };
        let whitespace = &text[ws.start..ws.end];
        let obstacle = obstacle(trimmed, whitespace, &text[ws.end..]).or_else(|| {
            // The parser recognizes no reference before a tab in a heading.
            (has_link_definitions
                && trimmed.ends_with(']')
                && whitespace.contains('\t')
                && in_heading())
            .then_some(
                "the brackets before it could become a link; remove it if you want one, or write \
                 `\\]`",
            )
        });
        let finding = ctx.finding(ws, "trailing whitespace");
        sink.report(match obstacle {
            None => finding
                .help("remove the whitespace at the end of the line")
                .fix(Fix::replace("remove trailing whitespace", ws, "")),
            Some(reason) => finding.help(format!(
                "change this by hand: without the whitespace, {reason}"
            )),
        });
    }
}

/// What could happen if `whitespace` is removed between `content`, the
/// beginning of its line, and `after`, and how to avoid it. `None` if nothing
/// changes but the whitespace.
///
/// Does not check whether the surrounding lines really have this effect.
fn obstacle(content: &str, whitespace: &str, after: &str) -> Option<&'static str> {
    // A line of the parser also ends at a lone carriage return.
    let line = content.rsplit('\r').next().unwrap_or(content);
    let has_tab = whitespace.contains('\t');
    let without_hashes = line.trim_end_matches('#');
    if content.ends_with('\r') && after.starts_with('\n') {
        Some(
            "the carriage return before it and the line feed after it become one line ending; \
             first replace the carriage return with a line feed",
        )
    } else if line.ends_with('\\') {
        Some(
            "the backslash before it could become a hard line break; remove the backslash too, or \
             write `\\\\`",
        )
    } else if after.is_empty() && ["[ ]", "[x]", "[X]"].iter().any(|b| line.ends_with(b)) {
        Some("the checkbox before it could become text; add a line ending or the text of the task")
    } else if has_tab
        && line.contains('|')
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t' | '>' | '*' | '+'))
    {
        // The parser accepts no tab in a delimiter row, which can also follow
        // the markers of block quotes and list items.
        Some(
            "this line and the one above it could become a table; remove it if you want one, or \
             write `\\|`",
        )
    } else if has_tab
        && without_hashes.len() < line.len()
        && without_hashes.ends_with(char::is_whitespace)
    {
        // The parser recognizes no closing sequence before a tab.
        Some(
            "the `#` before it could disappear from the text of the heading; remove both, or \
             write `\\#`",
        )
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use crate::diagnostics::apply_fixes;
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG402", VALID_MADR).is_empty());
    }

    #[test]
    fn hard_breaks_and_code_are_kept() {
        assert!(run("MG402", "line one  \nline two\n\n```\ncode   \n```\n").is_empty());
    }

    #[test]
    fn reports_and_fixes() {
        let text = "# Title \r\n\r\ntext\t\r\n   \r\n* item \r\n";
        let d = run("MG402", text);
        assert_eq!(positions(&d), vec![(1, 8), (3, 5), (4, 1), (5, 7)]);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(fixed.text, "# Title\r\n\r\ntext\r\n\r\n* item\r\n");
        assert!(run("MG402", &fixed.text).is_empty());
    }

    #[test]
    fn hard_break_at_paragraph_end_is_not_a_break() {
        // Two spaces at the end of a paragraph do not form a hard break.
        assert_eq!(run("MG402", "last line  \n\nnext paragraph\n").len(), 1);
    }

    #[test]
    fn no_fix_that_changes_the_meaning() {
        for (text, reason) in [
            ("f\r\t\n-\n", "one line ending"),
            ("f\\ \ng\n", "hard line break"),
            ("f\\\t\r\ng\n", "hard line break"),
            ("* [ ] ", "checkbox"),
            ("a|b\n-|-\t\nc|d\n", "table"),
            ("> |a|\r> |-|\t\n", "table"),
            ("a\n* -|-\t\n", "table"),
            ("# T #\t\n", "heading"),
            ("# [a]\t\n\n[a]: b\n", "link"),
        ] {
            let d = run("MG402", text);
            assert_eq!(d.len(), 1, "{text:?}");
            assert!(d[0].fix.is_none(), "{text:?}");
            let help = d[0].help.as_deref().unwrap_or_default();
            assert!(help.contains(reason), "{text:?}: {help}");
        }
    }

    #[test]
    fn similar_lines_are_fixed() {
        for text in [
            "f\r\t\r\n",
            "f\r\t",
            "f\\g \n",
            "* [ ] \n",
            "|a|b|\t\n|-|-| \n|c|d|\t\n",
            "# T # \n",
            "# C#\t\n",
            "in C#\t\n",
            "# [a]\t\n",
            "[a]\t\n\n[a]: b\n",
        ] {
            let d = run("MG402", text);
            assert!(
                !d.is_empty() && d.iter().all(|d| d.fix.is_some()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn front_matter_is_not_checked() {
        assert!(run("MG402", "---\nstatus: x  \n---\n# T\n").is_empty());
    }
}
