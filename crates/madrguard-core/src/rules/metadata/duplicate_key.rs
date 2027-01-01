use super::{needs_a_key, root};
use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG202",
        name: "front-matter-duplicate-key",
        category: Category::Metadata,
        default_severity: Severity::Error,
        formats: MADR_ONLY,
        summary: "Front matter keys must be unique",
        description: "Reports keys that occur more than once in the same YAML mapping, at any nesting level. Many YAML loaders silently keep only one of the values.",
        rationale: "With duplicate keys it is unclear which value is meant, and tools disagree on the result.",
        valid_example: "---\nstatus: accepted\n---",
        invalid_example: "---\nstatus: proposed\nstatus: accepted\n---",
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
    root.walk_duplicate_keys(&mut |name, key, first| {
        sink.report(
            ctx.finding(key, format!("duplicate front matter key `{name}`"))
                .help("remove one of the entries")
                .related(ctx.path().clone(), Some(first), "first defined here"),
        );
    });
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG202", VALID_MADR).is_empty());
    }

    #[test]
    fn duplicate_top_level_key() {
        let d = run(
            "MG202",
            "---\nstatus: proposed\nstatus: accepted\n---\n# T\n",
        );
        assert_eq!(positions(&d), vec![(3, 1)]);
        assert_eq!(d[0].related.len(), 1);
    }

    #[test]
    fn duplicate_nested_key_and_same_key_in_different_mappings() {
        let text = "---\na:\n  x: 1\n  x: 2\nb:\n  x: 3\n---\n# T\n";
        assert_eq!(positions(&run("MG202", text)), vec![(4, 3)]);
    }

    #[test]
    fn threefold_key_in_nested_mapping_refers_to_the_first() {
        let text = "---\na:\n  - x: 1\n    'x': 2\n    x: 3\n---\n# T\n";
        let d = run("MG202", text);
        assert_eq!(positions(&d), vec![(4, 5), (5, 5)]);
        for finding in &d {
            assert_eq!(finding.message, "duplicate front matter key `x`");
            let first = finding.related[0]
                .location
                .start
                .map(|p| (p.line, p.column));
            assert_eq!(first, Some((3, 5)));
        }
    }

    #[test]
    fn invalid_yaml_is_left_to_mg201() {
        assert!(run("MG202", "---\na: [\na: 1\n---\n# T\n").is_empty());
    }
}
