use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG109",
        name: "multiple-titles",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: MADR_ONLY,
        summary: "Only the title may be a level 1 heading",
        description: "Reports every top-level level 1 heading (ATX `#` or Setext `===`) after the first one.",
        rationale: "A MADR documents one decision and therefore has one title.",
        valid_example: "# Use PostgreSQL for Persistence\n\n## Context and Problem Statement",
        invalid_example: "# Use PostgreSQL for Persistence\n\n# Context and Problem Statement",
        madrlint: &["MADR05"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    let mut titles = md.titles();
    let Some(first) = titles.next() else { return };
    for extra in titles {
        sink.report(
            ctx.finding(
                extra.span,
                format!("`{}` is a second level 1 heading", extra.text),
            )
            .help("use level 2 or lower for everything but the title")
            .related(ctx.path().clone(), Some(first.span), "the title"),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG109", VALID_MADR).is_empty());
    }

    #[test]
    fn atx_and_setext_duplicates() {
        let d = run("MG109", "# A\n\n# B\n\nC\n=\n");
        assert_eq!(positions(&d), vec![(3, 1), (5, 1)]);
    }

    #[test]
    fn code_block_examples_are_ignored() {
        assert!(run("MG109", "# A\n\n```markdown\n# B\n```\n").is_empty());
    }
}
