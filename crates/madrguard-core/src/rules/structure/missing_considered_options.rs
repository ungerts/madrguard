use super::missing_element_span;
use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG103",
        name: "missing-considered-options",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The ADR must list the considered options",
        description: "Reports ADRs without considered options. In MADR, the section headings `Considered Options`, `Considered Alternatives`, `Explored Options` and `Explored Alternatives` are accepted (case-insensitive). In YADR, it is the `considered-options` sequence; a null value or an empty sequence counts as missing.",
        rationale: "A decision is only meaningful in comparison to its alternatives.",
        valid_example: "## Considered Options\n\n* PostgreSQL\n* MongoDB",
        invalid_example: "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        madrlint: &["MADR01c"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if ctx.adr().considered_options.is_none() {
        sink.report(
            ctx.finding(
                missing_element_span(ctx),
                "the ADR does not list the considered options",
            )
            .help(ctx.for_format(
                "add a `## Considered Options` section with one list item per option",
                "add a `considered-options` sequence with one anchored item per option, such as `- &postgresql PostgreSQL`",
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, run};

    #[test]
    fn valid_with_aliases() {
        assert!(run("MG103", VALID_MADR).is_empty());
        assert!(run("MG103", "# T\n\n## Explored Alternatives\n\n* a\n").is_empty());
    }

    #[test]
    fn missing() {
        assert_eq!(run("MG103", "# T\n\n## Context\n\nx\n").len(), 1);
    }

    #[test]
    fn heading_in_fenced_example_does_not_count() {
        assert_eq!(
            run("MG103", "# T\n\n```md\n## Considered Options\n```\n").len(),
            1
        );
    }
}
