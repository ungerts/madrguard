use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG110",
        name: "heading-level",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Template headings must have the level of the MADR template",
        description: "Reports a heading that names a MADR template section but has a different level than in the template. `Consequences` and `Confirmation` have level 3; `Context and Problem Statement`, `Decision Drivers`, `Considered Options`, `Decision Outcome`, `Pros and Cons of the Options` and `More Information` have level 2. Other headings are not checked.",
        rationale: "Consistent levels give all MADRs the same outline.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n### Consequences\n\n* Good, because no training is needed",
        invalid_example: "### Considered Options\n\n* PostgreSQL\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n#### Consequences\n\n* Good, because no training is needed",
        madrlint: &["MADR06"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    sink.not_applicable(); // Unless a heading below level 1 names a section.
    for heading in md.headings.iter().filter(|h| h.top_level) {
        let Some(section) = heading.known else {
            continue;
        };
        // A level 1 heading is the title or reported by MG109.
        if heading.level == 1 {
            continue;
        }
        sink.performed();
        let expected = section.expected_level();
        if heading.level != expected {
            sink.report(
                ctx.finding(
                    heading.span,
                    format!(
                        "`{}` has heading level {}, but the MADR template uses level {expected}",
                        heading.text, heading.level
                    ),
                )
                .help(format!(
                    "write it as `{} {}`",
                    "#".repeat(expected.into()),
                    section.title()
                )),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG110", VALID_MADR).is_empty());
    }

    #[test]
    fn wrong_levels() {
        let text = "# T\n\n### Considered Options\n\n* a\n\n## Decision Outcome\n\nx\n\n#### Consequences\n\n* b\n\n## Confirmation\n\nc\n";
        let d = run("MG110", text);
        assert_eq!(positions(&d), vec![(3, 1), (11, 1), (15, 1)]);
    }

    #[test]
    fn unknown_headings_are_not_checked() {
        assert!(run("MG110", "# T\n\n#### Something else\n\nx\n").is_empty());
    }

    #[test]
    fn setext_level_two_is_fine() {
        assert!(run("MG110", "T\n=\n\nDecision Outcome\n----------------\n\nx\n").is_empty());
    }
}
