use std::collections::HashMap;

use super::{root, walk};
use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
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
    let Some(root) = root(ctx) else { return };
    walk(root, &mut |node| {
        let YamlNode::Mapping { entries, .. } = node else {
            return;
        };
        let mut seen: HashMap<&str, &YamlNode> = HashMap::new();
        for (key, _) in entries {
            let Some(name) = key.as_scalar() else {
                continue;
            };
            match seen.get(name) {
                Some(first) => sink.report(
                    ctx.finding(key.span(), format!("duplicate front matter key `{name}`"))
                        .help("remove one of the entries")
                        .related(ctx.path().clone(), Some(first.span()), "first defined here"),
                ),
                None => {
                    seen.insert(name, key);
                }
            }
        }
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
    fn invalid_yaml_is_left_to_mg201() {
        assert!(run("MG202", "---\na: [\na: 1\n---\n# T\n").is_empty());
    }
}
