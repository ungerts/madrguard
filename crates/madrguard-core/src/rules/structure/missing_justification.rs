use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG108",
        name: "missing-justification",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: Formats::Any,
        summary: "The chosen option must be justified",
        description: "Reports a chosen option without a recognizable justification. For MADR this is a heuristic: after the option title, the statement must contain one of the whole words `because`, `since`, `as`, `rationale`, `reason(s)`, `reasoning`, `justification`, `justified`, `motivation` or `motivated`, or end with a colon followed by a list of reasons. Words inside the quoted option title and keywords embedded in other words (`was`, `reasonable`, `easy`) do not count (see madrlint issue #40). In YADR, `decision-outcome.chosen-option.justification` must be present and not empty. The check cannot judge whether the reason is good.",
        rationale: "The reason for a decision is needed to judge whether it still holds when circumstances change.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\". The value was 5.",
        madrlint: &["MADR04"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(chosen) = ctx.adr().outcome.as_ref().and_then(|o| o.chosen.as_ref()) else {
        return sink.not_applicable();
    };
    if chosen.justification.is_none() {
        let mut finding = ctx
            .finding(chosen.statement.span, format!("the chosen option `{}` has no justification", chosen.title.value))
            .help(ctx.for_format(
                "add the reason to the statement: `Chosen option: \"<option>\", because <justification>`",
                "add a `justification` to `chosen-option`",
            ));
        // YADR has a key for the justification, so nothing is guessed there.
        if ctx.markdown().is_some() {
            finding = finding.explanation("Justifications are recognized by rationale keywords such as `because`; this is a heuristic, not a judgement of the reason.");
        }
        sink.report(finding);
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, VALID_YADR, run, run_yadr};

    fn outcome(statement: &str) -> String {
        format!("# T\n\n## Decision Outcome\n\n{statement}\n")
    }

    #[test]
    fn valid_keywords() {
        assert!(run("MG108", VALID_MADR).is_empty());
        for s in [
            "Chosen option: \"X\", since it is fast.",
            "Chosen option: \"X\", as it is fast.",
            "Chosen option: \"X\". Rationale: speed.",
            "Chosen option: \"X\", because:\n\n* fast\n* cheap",
            "Chosen option: \"X\":\n\n* fast\n* cheap",
        ] {
            assert!(run("MG108", &outcome(s)).is_empty(), "{s}");
        }
    }

    #[test]
    fn issue_40_keywords_inside_words_are_not_justifications() {
        for s in [
            "Chosen option: \"X\". The value was 5.",
            "Chosen option: \"X\", which is reasonable.",
            "Chosen option: \"X\"; easy to use from bash and JavaScript.",
        ] {
            assert_eq!(run("MG108", &outcome(s)).len(), 1, "{s}");
        }
    }

    #[test]
    fn issue_40_rationale_before_statement_is_irrelevant() {
        // A keyword before the statement does not block a later `because`.
        assert!(
            run(
                "MG108",
                &outcome("Rationale first. Chosen option: \"X\", because it fits.")
            )
            .is_empty()
        );
    }

    #[test]
    fn keyword_inside_quoted_title_is_ignored() {
        assert_eq!(
            run("MG108", &outcome("Chosen option: \"Use X as Y\".")).len(),
            1
        );
    }

    #[test]
    fn only_madr_findings_explain_the_keywords() {
        let madr = run("MG108", &outcome("Chosen option: \"X\"."));
        assert_eq!(madr.len(), 1);
        assert_eq!(
            madr[0].explanation.as_deref(),
            Some(
                "Justifications are recognized by rationale keywords such as `because`; this is a heuristic, not a judgement of the reason."
            )
        );

        let text = VALID_YADR.replace("    justification: the team knows it well\n", "");
        let yadr = run_yadr("MG108", &text);
        assert_eq!(yadr.len(), 1);
        assert_eq!(yadr[0].explanation, None);
        assert_eq!(
            yadr[0].help.as_deref(),
            Some("add a `justification` to `chosen-option`")
        );
    }

    #[test]
    fn empty_statement_is_left_to_mg106() {
        for s in [
            "Chosen option:\n\nWe will see.",
            "Chosen option:\n  * **X**",
        ] {
            assert!(run("MG108", &outcome(s)).is_empty(), "{s}");
        }
    }

    #[test]
    fn reasons_as_further_list_items_without_keyword_are_reported() {
        let s = "* Chosen option: \"X\"\n* Works with JavaScript\n* Easy to use";
        assert_eq!(run("MG108", &outcome(s)).len(), 1);
    }
}
