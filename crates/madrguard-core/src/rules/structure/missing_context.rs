use super::missing_element_span;
use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG102",
        name: "missing-context",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The ADR must describe its context and problem statement",
        description: "Reports ADRs without a context and problem statement. In MADR, the section headings `Context and Problem Statement`, `Context and Problem` and `Context` are accepted (case-insensitive). In YADR, it is the `context-and-problem-statement` key; a null or empty value counts as missing.",
        rationale: "Without the problem, a decision cannot be understood or re-evaluated later.",
        valid_example: "# Use PostgreSQL\n\n## Context and Problem Statement\n\nOrders must survive a restart. Which database should we use?",
        invalid_example: "# Use PostgreSQL\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB",
        madrlint: &["MADR01b"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if ctx.adr().context.is_none() {
        sink.report(
            ctx.finding(
                missing_element_span(ctx),
                "the ADR has no context and problem statement",
            )
            .help(ctx.for_format(
                "add a `## Context and Problem Statement` section that describes the problem",
                "add a `context-and-problem-statement` key that describes the problem",
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid_with_aliases() {
        assert!(run("MG102", VALID_MADR).is_empty());
        assert!(run("MG102", "# T\n\n## Context\n\nx\n").is_empty());
        assert!(run("MG102", "# T\n\n## context and problem\n\nx\n").is_empty());
    }

    #[test]
    fn missing_points_at_title() {
        let d = run("MG102", "\n# T\n\n## Considered Options\n\n* a\n");
        assert_eq!(positions(&d), vec![(2, 1)]);
    }

    #[test]
    fn similar_heading_is_not_accepted() {
        assert_eq!(run("MG102", "# T\n\n## Contextual Notes\n\nx\n").len(), 1);
    }
}
