use crate::diagnostics::Severity;
use crate::formats::yadr::schema::{self, Presence, Visit};
use crate::rules::{Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink, YADR_ONLY};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG117",
        name: "yadr-missing-element",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: YADR_ONLY,
        summary: "YADR documents should contain the elements the YADR schema requires",
        description: "Reports elements that the YADR schema (adr/yadr 0.1.0) requires and that are absent or null: `decision-drivers`, `decision-outcome.consequences`, `consequences.neutral`, and `pros` and `cons` in each entry of `pros-and-cons-of-the-options`. An empty sequence (`neutral: []`) is accepted. The other required elements (title, context and problem statement, considered options, decision outcome, chosen option and justification) are reported by MG101-MG108. The YADR full template calls decision drivers and consequences optional, which is why this rule is a warning.",
        rationale: "Documents that lack schema-required elements fail validation against the YADR JSON schema, even though the YADR templates present some of them as optional.",
        valid_example: "decision-drivers:\n  - durability\ndecision-outcome:\n  consequences:\n    positive: [fast]\n    neutral: []",
        invalid_example: "decision-drivers:\n  - durability\ndecision-outcome:\n  consequences:\n    positive: [fast]",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = ctx.yadr().and_then(|y| y.root()) else {
        return sink.skip_incomplete(ctx.path());
    };
    schema::walk(root, &mut |visit| {
        let Visit::Missing {
            parent,
            field,
            node,
        } = visit
        else {
            return;
        };
        if field.presence != Presence::Required {
            return;
        }
        let path = if parent.is_empty() {
            format!("`{}`", field.key)
        } else {
            format!("`{}` in `{parent}`", field.key)
        };
        sink.report(
            ctx.finding(
                Span::empty(node.span().start),
                format!("{path} is required by the YADR schema"),
            )
            .help(format!(
                "add `{}`; an empty sequence `[]` is allowed",
                field.key
            )),
        );
    });
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_YADR, positions, run, run_yadr};

    #[test]
    fn valid() {
        assert!(run_yadr("MG117", VALID_YADR).is_empty());
    }

    #[test]
    fn missing_drivers_and_consequences() {
        let text = "title: T\ndecision-outcome:\n  chosen-option:\n    link: x\n";
        let d = run_yadr("MG117", text);
        let messages: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "`decision-drivers` is required by the YADR schema",
                "`consequences` in `decision-outcome` is required by the YADR schema",
            ]
        );
        assert_eq!(positions(&d), vec![(1, 1), (3, 3)]);
    }

    #[test]
    fn neutral_and_pros_and_cons() {
        let text = "decision-drivers: []\npros-and-cons-of-the-options:\n  a:\n    pros: [x]\n  b:\ndecision-outcome:\n  consequences:\n    positive: [x]\n    neutral:\n";
        let d = run_yadr("MG117", text);
        let messages: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "`cons` in `pros-and-cons-of-the-options.a` is required by the YADR schema",
                // Same position: ordered by message.
                "`cons` in `pros-and-cons-of-the-options.b` is required by the YADR schema",
                "`pros` in `pros-and-cons-of-the-options.b` is required by the YADR schema",
                "`neutral` in `decision-outcome.consequences` is required by the YADR schema",
            ]
        );
    }

    #[test]
    fn elements_covered_by_other_rules_are_not_reported() {
        assert_eq!(run_yadr("MG117", "decision-drivers: []\n").len(), 0);
    }

    #[test]
    fn markdown_is_not_checked() {
        assert!(run("MG117", "# T\n").is_empty());
    }
}
