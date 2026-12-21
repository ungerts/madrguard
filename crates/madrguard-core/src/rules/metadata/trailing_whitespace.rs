use super::{front_matter, lines, walk};
use crate::diagnostics::{Fix, Severity};
use crate::formats::yaml::{ScalarKind, YamlNode};
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG203",
        name: "front-matter-trailing-whitespace",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Front matter lines must not end with whitespace",
        description: "Reports spaces and tabs at the end of front matter lines (yamllint `trailing-spaces`). The fix removes them, except inside literal and folded block scalars, where the whitespace would be part of the value.",
        rationale: "Trailing whitespace is invisible noise that causes spurious diffs.",
        valid_example: "---\nstatus: accepted\n---",
        invalid_example: "---\nstatus: accepted   \n---",
        madrlint: &[],
        fixable: true,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(fm) = front_matter(ctx) else { return };
    let text = ctx.source.text();
    let mut block_scalars: Vec<Span> = Vec::new();
    if let Some(root) = &fm.yaml.root {
        walk(root, &mut |node| {
            if let YamlNode::Scalar {
                kind: ScalarKind::Literal | ScalarKind::Folded,
                span,
                ..
            } = node
            {
                block_scalars.push(*span);
            }
        });
    }
    for line in lines(text, fm.content_span) {
        let content = ctx.source.slice(line);
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() == content.len() {
            continue;
        }
        let span = Span::new(line.start + trimmed.len(), line.end);
        let mut finding = ctx
            .finding(span, "trailing whitespace in front matter")
            .help("remove the whitespace at the end of the line");
        if !block_scalars
            .iter()
            .any(|b| b.start <= span.start && span.start <= b.end)
        {
            finding = finding.fix(Fix::replace("remove trailing whitespace", span, ""));
        }
        sink.report(finding);
    }
}

#[cfg(test)]
mod tests {
    use crate::diagnostics::apply_fixes;
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG203", VALID_MADR).is_empty());
        assert!(
            run("MG203", "# T   \n").is_empty(),
            "body whitespace is MG402's job"
        );
    }

    #[test]
    fn reports_and_fixes() {
        let text = "---\nstatus: accepted  \ndate: 2024-01-01\t\r\n---\n# T\n";
        let d = run("MG203", text);
        assert_eq!(positions(&d), vec![(2, 17), (3, 17)]);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(
            fixed.text,
            "---\nstatus: accepted\ndate: 2024-01-01\r\n---\n# T\n"
        );
        assert!(run("MG203", &fixed.text).is_empty());
    }

    #[test]
    fn no_fix_inside_block_scalar() {
        let text = "---\nnotes: |\n  line  \n---\n# T\n";
        let d = run("MG203", text);
        assert_eq!(d.len(), 1);
        assert!(d[0].fix.is_none());
    }
}
