use super::{needs_a_key, root, walk};
use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG205",
        name: "front-matter-empty-value",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Front matter keys must have values",
        description: "Reports mapping entries without a value, such as `status:` (yamllint `empty-values`). Write the value or remove the key; MADR metadata is optional.",
        rationale: "An empty key is usually a forgotten template field and reads as null.",
        valid_example: "---\nstatus: accepted\n---",
        invalid_example: "---\nstatus:\ndate: 2024-05-01\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = root(ctx, sink) else {
        return;
    };
    needs_a_key(root, sink);
    walk(root, &mut |node| {
        let YamlNode::Mapping { entries, .. } = node else {
            return;
        };
        for (key, value) in entries {
            if matches!(value, YamlNode::Scalar { empty: true, .. }) {
                let name = key.as_scalar().unwrap_or("?");
                sink.report(
                    ctx.finding(
                        key.span(),
                        format!("front matter key `{name}` has no value"),
                    )
                    .help("add a value or remove the key"),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG205", VALID_MADR).is_empty());
        assert!(run("MG205", "---\ntags: []\nnote: \"\"\n---\n# T\n").is_empty());
    }

    #[test]
    fn empty_values() {
        let d = run(
            "MG205",
            "---\nstatus:\ndate: 2024-01-01\nnested:\n  x:\n---\n# T\n",
        );
        assert_eq!(positions(&d), vec![(2, 1), (5, 3)]);
    }
}
