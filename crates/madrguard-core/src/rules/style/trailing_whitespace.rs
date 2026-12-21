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
        description: "Reports spaces and tabs at the end of lines in the Markdown body. Trailing whitespace that forms a hard line break (two or more spaces before a line end inside a paragraph) and whitespace inside code blocks are content and are not reported. Front matter is checked by MG203. The fix removes the whitespace.",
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
        sink.report(
            ctx.finding(ws, "trailing whitespace")
                .help("remove the whitespace at the end of the line")
                .fix(Fix::replace("remove trailing whitespace", ws, "")),
        );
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
    fn front_matter_is_not_checked() {
        assert!(run("MG402", "---\nstatus: x  \n---\n# T\n").is_empty());
    }
}
