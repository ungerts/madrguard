use crate::diagnostics::Severity;
use crate::formats::madr::MadrSection;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG113",
        name: "section-order",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Template sections must appear in template order",
        description: "Reports a level 2 template section that appears after a section that follows it in the MADR template. The order is: Context and Problem Statement, Decision Drivers, Considered Options, Decision Outcome, Pros and Cons of the Options, More Information. Absent sections and headings that are not part of the template are ignored.",
        rationale: "A fixed order lets readers find their way in every MADR.",
        valid_example: "## Context and Problem Statement\n\nWhich database?\n\n## Considered Options\n\n* PostgreSQL\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "## Context and Problem Statement\n\nWhich database?\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.\n\n## Considered Options\n\n* PostgreSQL",
        madrlint: &["MADR08b"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    let rank = |s: MadrSection| MadrSection::ALL.iter().position(|x| *x == s);
    let mut latest: Option<(usize, &crate::formats::madr::Heading)> = None;
    for heading in md.headings.iter().filter(|h| h.top_level) {
        let Some(section) = heading.known.filter(|s| s.expected_level() == 2) else {
            continue;
        };
        let Some(position) = rank(section) else {
            continue;
        };
        match latest {
            Some((latest_rank, later)) if position < latest_rank => {
                sink.report(
                    ctx.finding(
                        heading.span,
                        format!("`{}` must come before `{}`", heading.text, later.text),
                    )
                    .help("reorder the sections to follow the MADR template")
                    .related(
                        ctx.path().clone(),
                        Some(later.span),
                        "this section belongs after it",
                    ),
                );
            }
            _ => latest = Some((position, heading)),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG113", VALID_MADR).is_empty());
        let full = "# T\n\n## Context\n\nx\n\n## Decision Drivers\n\n* d\n\n## Considered Options\n\n* a\n\n## Decision Outcome\n\nc\n\n## Pros and Cons of the Options\n\n### a\n\n* Good\n\n## More Information\n\nm\n";
        assert!(run("MG113", full).is_empty());
    }

    #[test]
    fn outcome_before_options() {
        let d = run(
            "MG113",
            "# T\n\n## Context\n\nx\n\n## Decision Outcome\n\nc\n\n## Considered Options\n\n* a\n",
        );
        assert_eq!(positions(&d), vec![(11, 1)]);
    }

    #[test]
    fn every_section_preceded_by_a_later_one_is_reported() {
        let text =
            "# T\n\n## More Information\n\nm\n\n## Context\n\nx\n\n## Considered Options\n\n* a\n";
        assert_eq!(run("MG113", text).len(), 2);
    }

    #[test]
    fn unknown_sections_are_ignored() {
        assert!(run("MG113", "# T\n\n## Notes\n\nn\n\n## Context\n\nx\n").is_empty());
    }
}
