use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG112",
        name: "title-not-first",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "The title must come before all other headings",
        description: "Reports a title (the first level 1 heading) that is preceded by other headings.",
        rationale: "Readers and tools expect the decision's name at the top of the document.",
        valid_example: "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?",
        invalid_example: "## Context and Problem Statement\n\nWhich database?\n\n# Use PostgreSQL",
        madrlint: &["MADR08a"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    let mut top = md.headings.iter().filter(|h| h.top_level);
    let Some(first) = top.next() else { return };
    if first.level == 1 {
        return;
    }
    if let Some(title) = md.titles().next() {
        sink.report(
            ctx.finding(title.span, "the title is not the first heading")
                .help("move the level 1 heading to the top of the document")
                .related(
                    ctx.path().clone(),
                    Some(first.span),
                    "this heading comes first",
                ),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG112", VALID_MADR).is_empty());
    }

    #[test]
    fn title_after_section() {
        let d = run("MG112", "## Context\n\nx\n\n# T\n");
        assert_eq!(positions(&d), vec![(5, 1)]);
    }

    #[test]
    fn no_title_is_left_to_mg101() {
        assert!(run("MG112", "## Context\n\nx\n").is_empty());
    }
}
