use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG105",
        name: "empty-section",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Sections must not be empty",
        description: "Reports level 2 and deeper headings that are followed neither by content nor by subsections. HTML comments do not count as content. The title (level 1) is not checked; missing sections are reported by MG102-MG104.",
        rationale: "An empty section is usually a forgotten part of the template.",
        valid_example: "## Decision Drivers\n\n* Operating effort\n\n## Considered Options\n\n* PostgreSQL",
        invalid_example: "## Decision Drivers\n\n<!-- optional -->\n\n## Considered Options\n\n* PostgreSQL",
        madrlint: &["MADR02"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    sink.not_applicable(); // Unless there is a heading below level 1.
    for section in &md.sections {
        if md.heading_of(section).level > 1 {
            sink.performed();
        }
        if !md.is_empty_section(section) {
            continue;
        }
        let heading = md.heading_of(section);
        sink.report(
            ctx.finding(heading.span, format!("section `{}` is empty", heading.text))
                .help("fill the section or, if it is optional, remove it"),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG105", VALID_MADR).is_empty());
    }

    #[test]
    fn section_with_only_subsections_is_not_empty() {
        assert!(
            run(
                "MG105",
                "# T\n\n## Pros and Cons of the Options\n\n### A\n\n* Good\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn comment_only_and_trailing_sections_are_empty() {
        let d = run(
            "MG105",
            "# T\n\n## Decision Drivers\n\n<!-- optional -->\n\n## Considered Options\n\n* a\n\n## More Information\n",
        );
        assert_eq!(positions(&d), vec![(3, 1), (11, 1)]);
    }

    #[test]
    fn code_block_counts_as_content() {
        assert!(run("MG105", "# T\n\n## More Information\n\n```\ncode\n```\n").is_empty());
    }

    #[test]
    fn title_only_document_is_not_reported() {
        assert!(run("MG105", "# T\n").is_empty());
    }
}
