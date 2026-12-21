use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG101",
        name: "missing-title",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The ADR must have a non-empty title",
        description: "Reports ADRs without a title. In MADR, the title is the first level 1 heading; a heading without text counts as missing. In YADR, it is the `title` key; a null or empty value counts as missing.",
        rationale: "The title names the decision and is how readers find and refer to it.",
        valid_example: "# Use PostgreSQL for Persistence\n\n## Context and Problem Statement\n...",
        invalid_example: "## Context and Problem Statement\n\nOrders must survive a restart.",
        madrlint: &["MADR01a"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    match &ctx.adr().title {
        None => sink.report(
            ctx.finding(ctx.start_span(), "the ADR has no title")
                .help(ctx.for_format(
                    "add a level 1 heading that states the decision, such as `# Use PostgreSQL for Persistence`",
                    "add a `title` key that states the decision, such as `title: Use PostgreSQL for Persistence`",
                )),
        ),
        Some(title) if title.value.trim().is_empty() => sink.report(
            ctx.finding(title.span, "the title is empty")
                .help(ctx.for_format(
                    "write the decision into the level 1 heading",
                    "write the decision into the `title` value",
                )),
        ),
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG101", VALID_MADR).is_empty());
        assert!(run("MG101", "Title\n=====\n").is_empty());
    }

    #[test]
    fn missing_title_points_at_body_start() {
        let d = run("MG101", "---\nstatus: accepted\n---\n## Context\n");
        assert_eq!(positions(&d), vec![(4, 1)]);
    }

    #[test]
    fn empty_title() {
        let d = run("MG101", "#\n\n## Context\n");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("empty"));
    }

    #[test]
    fn heading_inside_code_block_is_not_a_title() {
        assert_eq!(run("MG101", "```\n# Title\n```\n").len(), 1);
    }

    #[test]
    fn empty_document() {
        assert_eq!(positions(&run("MG101", "")), vec![(1, 1)]);
    }
}
