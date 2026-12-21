use crate::diagnostics::{Fix, Severity};
use crate::formats::madr::ListMarker;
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
        description: "Reports unordered list items, at any nesting depth, whose marker differs from `style.list_marker`: `*` (default, the MADR convention), `-`, `+`, or `consistent` (the marker of the first item in the document). Ordered lists and list-like text in code blocks are ignored. The fix replaces the marker character. Note that in CommonMark, adjacent lists with different markers are separate lists; unifying the markers joins them.",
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
    let bullets = md.list_items.iter().filter_map(|item| match item.marker {
        ListMarker::Bullet(c) if !item.marker_span.is_empty() => Some((item, c)),
        _ => None,
    });
    let mut expected = ctx.config.style.list_marker.marker();
    for (item, marker) in bullets {
        let wanted = *expected.get_or_insert(marker);
        if marker == wanted {
            continue;
        }
        sink.report(
            ctx.finding(
                item.marker_span,
                format!("list item uses `{marker}` as marker; expected `{wanted}`"),
            )
            .help(format!("replace `{marker}` with `{wanted}`"))
            .fix(Fix::replace(
                format!("use `{wanted}` as list marker"),
                item.marker_span,
                wanted.to_string(),
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{Config, ListMarkerStyle};
    use crate::diagnostics::apply_fixes;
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
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path("0001-x.md"), text));
        let mut config = Config::default();
        config.style.list_marker = style;
        run_workspace("MG401", &ws, config, &ResourceResults::disabled()).len()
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

    #[test]
    fn crlf_fix() {
        let text = "- a\r\n- b\r\n";
        let d = run("MG401", text);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(fixed.text, "* a\r\n* b\r\n");
    }
}
