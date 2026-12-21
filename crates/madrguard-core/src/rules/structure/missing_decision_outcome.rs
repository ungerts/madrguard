use super::missing_element_span;
use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG104",
        name: "missing-decision-outcome",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The ADR must state the decision outcome",
        description: "Reports ADRs without a decision outcome (in MADR, a `Decision Outcome` section; in YADR, a `decision-outcome` mapping).",
        rationale: "The outcome is the decision itself; an ADR without it records no decision.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB",
        madrlint: &["MADR01d"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if ctx.adr().outcome.is_none() {
        sink.report(
            ctx.finding(missing_element_span(ctx), "the ADR does not state a decision outcome")
                .help(ctx.for_format(
                    "add a `## Decision Outcome` section starting with `Chosen option: \"<option>\", because <justification>`",
                    "add a `decision-outcome` mapping with `chosen-option` (`link` and `justification`)",
                )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, run};

    #[test]
    fn valid() {
        assert!(run("MG104", VALID_MADR).is_empty());
    }

    #[test]
    fn missing() {
        assert_eq!(run("MG104", "# T\n\n## Context\n\nx\n").len(), 1);
    }

    #[test]
    fn nested_in_blockquote_does_not_count() {
        assert_eq!(run("MG104", "# T\n\n> ## Decision Outcome\n> x\n").len(), 1);
    }
}
