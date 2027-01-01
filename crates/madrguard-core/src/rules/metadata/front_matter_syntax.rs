use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG201",
        name: "front-matter-syntax",
        category: Category::Metadata,
        default_severity: Severity::Error,
        formats: MADR_ONLY,
        summary: "Front matter must be valid YAML",
        description: "Reports YAML syntax errors in the front matter and an opening `---` line without a closing `---` or `...` line. MADRs without front matter are fine.",
        rationale: "Tools cannot process metadata that is not valid YAML.",
        valid_example: "---\nstatus: accepted\ndecision-makers: [Alice, Bob]\n---\n\n# Use PostgreSQL",
        invalid_example: "---\nstatus: accepted\ndecision-makers: [Alice, Bob\n---\n\n# Use PostgreSQL",
        madrlint: &["MADR21"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(md) = ctx.markdown() else { return };
    if md.front_matter.is_none() && md.unterminated_front_matter.is_none() {
        return sink.not_applicable();
    }
    if let Some(opening) = md.unterminated_front_matter {
        sink.report(
            ctx.finding(opening, "the front matter is not terminated")
                .help("close the YAML block with a line containing only `---`"),
        );
    }
    if let Some(error) = md
        .front_matter
        .as_ref()
        .and_then(|fm| fm.yaml.error.as_ref())
    {
        sink.report(
            ctx.finding(
                error.span,
                format!("invalid YAML in front matter: {}", error.message),
            )
            .help("correct the YAML syntax"),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG201", VALID_MADR).is_empty());
        assert!(run("MG201", "# No front matter\n").is_empty());
        assert!(run("MG201", "---\n---\n# Empty front matter\n").is_empty());
    }

    #[test]
    fn unclosed_flow_sequence() {
        let d = run(
            "MG201",
            "---\nstatus: accepted\ndecision-makers: [Alice, Bob\n---\n# T\n",
        );
        assert_eq!(d.len(), 1);
        assert!(d[0].location.start.is_some_and(|p| p.line >= 3));
    }

    #[test]
    fn unterminated() {
        let d = run("MG201", "---\nstatus: accepted\n\n# T\n");
        assert_eq!(positions(&d), vec![(1, 1)]);
    }

    #[test]
    fn crlf_front_matter() {
        assert!(run("MG201", "---\r\nstatus: accepted\r\n---\r\n# T\r\n").is_empty());
        let d = run("MG201", "---\r\na: [\r\n---\r\n# T\r\n");
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn tab_indentation_is_a_syntax_error() {
        assert_eq!(run("MG201", "---\ntags:\n\t- a\n---\n# T\n").len(), 1);
    }
}
