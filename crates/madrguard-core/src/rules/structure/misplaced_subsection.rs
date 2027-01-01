use crate::diagnostics::Severity;
use crate::formats::madr::MadrSection;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG111",
        name: "misplaced-subsection",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Consequences and Confirmation must be part of Decision Outcome",
        description: "Reports `Consequences` and `Confirmation` sections that do not belong to `Decision Outcome`, that is, whose nearest preceding level 2 heading is not `Decision Outcome`. A section directly after Decision Outcome that merely has the wrong level is left to MG110, so one mistake yields one diagnostic.",
        rationale: "Both sections describe the decision that was made, not the options or the context.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n### Consequences\n\n* Good, because no training is needed\n\n## More Information\n\nSee the minutes.",
        invalid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n## More Information\n\nSee the minutes.\n\n### Consequences\n\n* Good, because no training is needed",
        madrlint: &["MADR07a", "MADR07b"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    sink.not_applicable(); // Unless there is one of the two sections.
    let top: Vec<_> = md.headings.iter().filter(|h| h.top_level).collect();
    for (i, heading) in top.iter().enumerate() {
        if !matches!(
            heading.known,
            Some(MadrSection::Consequences | MadrSection::Confirmation)
        ) {
            continue;
        }
        sink.performed();
        let owner = top[..i].iter().rev().find(|h| h.level <= 2);
        if owner.is_some_and(|h| h.known == Some(MadrSection::DecisionOutcome)) {
            continue;
        }
        let mut finding = ctx
            .finding(
                heading.span,
                format!("`{}` is not part of `Decision Outcome`", heading.text),
            )
            .help("move the section, as a level 3 heading, below `## Decision Outcome`");
        if let Some(owner) = owner {
            finding = finding.related(
                ctx.path().clone(),
                Some(owner.span),
                "the section currently belongs here",
            );
        }
        sink.report(finding);
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG111", VALID_MADR).is_empty());
        assert!(
            run(
                "MG111",
                "# T\n\n## Decision Outcome\n\nx\n\n### Confirmation\n\ny\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn under_more_information() {
        let text = "# T\n\n## Decision Outcome\n\nx\n\n## More Information\n\ny\n\n### Consequences\n\n* z\n";
        let d = run("MG111", text);
        assert_eq!(positions(&d), vec![(11, 1)]);
        assert_eq!(d[0].related.len(), 1);
    }

    #[test]
    fn wrong_level_directly_after_outcome_is_left_to_mg110() {
        assert!(
            run(
                "MG111",
                "# T\n\n## Decision Outcome\n\nx\n\n## Consequences\n\n* z\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn before_any_level_two_heading() {
        assert_eq!(run("MG111", "# T\n\n### Confirmation\n\ny\n").len(), 1);
    }
}
