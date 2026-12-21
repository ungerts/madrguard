use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG106",
        name: "missing-chosen-option",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The decision outcome must name the chosen option",
        description: "Reports a decision outcome that does not name the chosen option. In MADR, a paragraph or list item of `Decision Outcome` must contain `Chosen option:` (also accepted: `Chosen alternative:`, `Selected option:`, `Selected alternative:`, and the MADR 4.x development wording `We chose option`), matched case-insensitively at word boundaries and ignoring inline formatting. The statement must name an option: `Chosen option:` with nothing after it does not count. An outcome written only as subsections (for example `### Option 2`) is reported too, because the statement must be in the section's own text. Empty outcome sections are left to MG105.",
        rationale: "Readers look for the decision first; an outcome without a clearly named choice is ambiguous.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "## Decision Outcome\n\nWe go with PostgreSQL.",
        madrlint: &["MADR03a"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(outcome) = &ctx.adr().outcome else {
        return;
    };
    let has_content = !outcome.text.trim().is_empty()
        || !outcome.consequences.is_empty()
        || outcome
            .confirmation
            .as_ref()
            .is_some_and(|c| !c.value.trim().is_empty());
    if outcome.chosen.is_none() && has_content {
        sink.report(
            ctx.finding(
                Span::empty(outcome.span.start),
                "the decision outcome does not name the chosen option",
            )
            .help("start the section with `Chosen option: \"<option>\", because <justification>`"),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid_variants() {
        assert!(run("MG106", VALID_MADR).is_empty());
        for statement in [
            "**Chosen option:** \"X\", because y.",
            "Selected option: X, because y.",
            "Chosen alternative: X, because y.",
            "We chose option \"X\", because y.",
            "* Chosen option: \"X\", because y.",
        ] {
            let text = format!("# T\n\n## Decision Outcome\n\n{statement}\n");
            assert!(run("MG106", &text).is_empty(), "{statement}");
        }
    }

    #[test]
    fn missing_statement() {
        let d = run(
            "MG106",
            "# T\n\n## Decision Outcome\n\nWe go with PostgreSQL.\n",
        );
        assert_eq!(positions(&d), vec![(3, 1)]);
    }

    #[test]
    fn prefix_inside_word_does_not_count() {
        assert_eq!(
            run(
                "MG106",
                "# T\n\n## Decision Outcome\n\nUnchosen option: X\n"
            )
            .len(),
            1
        );
    }

    #[test]
    fn empty_outcome_is_left_to_empty_section() {
        assert!(run("MG106", "# T\n\n## Decision Outcome\n\n<!-- todo -->\n").is_empty());
    }

    #[test]
    fn empty_statement_does_not_name_an_option() {
        for statement in [
            "Chosen option:\n\nWe will see.",
            "Chosen option: \"\"",
            "Chosen option:\n\n* **X**\n\nBecause it is small.",
        ] {
            let text = format!("# T\n\n## Decision Outcome\n\n{statement}\n");
            assert_eq!(positions(&run("MG106", &text)), vec![(3, 1)], "{statement}");
        }
    }

    #[test]
    fn outcome_with_only_subsections_is_reported() {
        let text = "# T\n\n## Decision Outcome\n\n### X\n\nWe take X because it is fast.\n";
        assert_eq!(positions(&run("MG106", text)), vec![(3, 1)]);
    }

    #[test]
    fn outcome_with_only_consequences_is_reported() {
        let text = "# T\n\n## Decision Outcome\n\n### Consequences\n\n* Good, because fast\n";
        assert_eq!(run("MG106", text).len(), 1);
    }

    #[test]
    fn statement_in_subsection_does_not_count() {
        let text =
            "# T\n\n## Decision Outcome\n\nSee below.\n\n### Consequences\n\n* Chosen option: X\n";
        assert_eq!(run("MG106", text).len(), 1);
    }
}
