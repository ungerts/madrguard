use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG107",
        name: "chosen-option-not-first",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "The chosen option must be stated first in Decision Outcome",
        description: "Reports a chosen-option statement that is not at the very beginning of the first paragraph or list item of the `Decision Outcome` section.",
        rationale: "Readers look for the decision first and should find it in the same place in every MADR.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\nWe discussed this at length.",
        invalid_example: "## Decision Outcome\n\nWe discussed this at length.\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        madrlint: &["MADR03b"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(statement) = ctx.markdown().and_then(|md| md.chosen_statement) else {
        return sink.not_applicable();
    };
    if statement.leading {
        return;
    }
    let mut finding = ctx
        .finding(
            statement.span,
            "the chosen option is not stated first in the decision outcome",
        )
        .help("move `Chosen option: ...` to the beginning of the section");
    if statement.first_content != statement.span {
        finding = finding.related(
            ctx.path().clone(),
            Some(statement.first_content),
            "this content precedes the statement",
        );
    }
    sink.report(finding);
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG107", VALID_MADR).is_empty());
        assert!(
            run(
                "MG107",
                "# T\n\n## Decision Outcome\n\n* Chosen option: X, because y\n* more\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn preceding_paragraph() {
        let d = run(
            "MG107",
            "# T\n\n## Decision Outcome\n\nWe discussed.\n\nChosen option: \"X\", because y.\n",
        );
        assert_eq!(positions(&d), vec![(7, 1)]);
        assert_eq!(d[0].related.len(), 1);
    }

    #[test]
    fn preceding_text_in_same_paragraph() {
        let d = run(
            "MG107",
            "# T\n\n## Decision Outcome\n\nAfter debate. Chosen option: \"X\", because y.\n",
        );
        assert_eq!(d.len(), 1);
        assert!(d[0].related.is_empty());
    }

    #[test]
    fn no_statement_is_left_to_mg106() {
        assert!(run("MG107", "# T\n\n## Decision Outcome\n\nWe go with X.\n").is_empty());
    }
}
