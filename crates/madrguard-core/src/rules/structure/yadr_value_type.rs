use crate::diagnostics::Severity;
use crate::formats::yadr::schema::{self, Shape, Visit};
use crate::formats::yaml::YamlNode;
use crate::rules::{Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink, YADR_ONLY};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG116",
        name: "yadr-value-type",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: YADR_ONLY,
        summary: "YADR values must have the types defined by the YADR schema",
        description: "Reports values of known YADR keys whose type differs from the YADR schema (adr/yadr 0.1.0): strings (for example `title`, `metadata.status`, `metadata.decision-makers`, `chosen-option.link`), sequences of strings (`decision-drivers`, `considered-options`, `pros`, `cons`, the consequence lists) and mappings (`metadata`, `decision-outcome`, `chosen-option`, `consequences`, each entry of `pros-and-cons-of-the-options`). Any non-null scalar counts as a string, and an alias counts as the anchored value. Null values are left to the rules for missing elements.",
        rationale: "Tools that convert YADR to JSON and validate it against the schema reject such documents, and renderers may drop the value.",
        valid_example: "decision-drivers:\n  - durability\n  - cost",
        invalid_example: "decision-drivers: durability and cost",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = ctx.yadr().and_then(|y| y.root()) else {
        return sink.skip_incomplete(ctx.path());
    };
    sink.not_applicable(); // Unless a known key has a value.
    schema::walk(root, &mut |visit| {
        let Visit::Value { path, field, value } = visit else {
            return;
        };
        if value.is_null() {
            return;
        }
        sink.performed();
        let mut report = |node: &YamlNode, what: &str, expected: &str| {
            sink.report(
                ctx.finding(
                    node.span(),
                    format!("{what} must be {expected}, found {}", describe(node)),
                )
                .help("see the YADR schema for the expected structure"),
            );
        };
        match field.shape {
            Shape::Text if !is_text(value) => {
                report(value, &format!("`{path}`"), field.shape.describe());
            }
            Shape::TextList => match value {
                YamlNode::Sequence { items, .. } => {
                    for item in items.iter().filter(|i| !is_text(i)) {
                        report(item, &format!("items of `{path}`"), "strings");
                    }
                }
                _ => report(value, &format!("`{path}`"), field.shape.describe()),
            },
            Shape::Map(_) if !matches!(value, YamlNode::Mapping { .. }) => {
                report(value, &format!("`{path}`"), field.shape.describe());
            }
            Shape::Entries(_) => match value {
                YamlNode::Mapping { entries, .. } => {
                    for (id, entry) in entries {
                        if !entry.is_null() && !matches!(entry, YamlNode::Mapping { .. }) {
                            let id = id.as_scalar().unwrap_or("?");
                            report(entry, &format!("`{path}.{id}`"), "a mapping");
                        }
                    }
                }
                _ => report(value, &format!("`{path}`"), field.shape.describe()),
            },
            _ => {}
        }
    });
}

/// A non-null scalar, or an alias to one.
fn is_text(node: &YamlNode) -> bool {
    match node {
        YamlNode::Alias { value, .. } => value.is_some(),
        YamlNode::Scalar { .. } => !node.is_null(),
        _ => false,
    }
}

fn describe(node: &YamlNode) -> String {
    match node {
        YamlNode::Alias { name, .. } => format!("an alias `*{name}` to a non-scalar node"),
        _ => format!("a {}", node.type_name()),
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_YADR, positions, run_yadr};

    #[test]
    fn valid() {
        assert!(run_yadr("MG116", VALID_YADR).is_empty());
    }

    #[test]
    fn wrong_types() {
        let text = "title: [a]\ndecision-drivers: durability\nconsidered-options:\n  - A\n  - {name: B}\nmetadata:\n  decision-makers: [Alice]\ndecision-outcome: accepted\n";
        let d = run_yadr("MG116", text);
        assert_eq!(
            positions(&d),
            vec![(1, 8), (2, 19), (5, 5), (7, 20), (8, 19)]
        );
        assert_eq!(d[0].message, "`title` must be a string, found a sequence");
        assert_eq!(
            d[2].message,
            "items of `considered-options` must be strings, found a mapping"
        );
        assert!(
            d[3].message
                .starts_with("`metadata.decision-makers` must be a string")
        );
    }

    #[test]
    fn nested_and_entries() {
        let text = "pros-and-cons-of-the-options:\n  a: text\n  b:\n  c:\n    pros: x\n    cons: []\ndecision-outcome:\n  chosen-option: *x\n";
        // `*x` is undefined, which is a syntax error: use a defined anchor.
        let text = text.replace("*x", "x");
        let d = run_yadr("MG116", &text);
        let messages: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "`pros-and-cons-of-the-options.a` must be a mapping, found a scalar",
                "`pros-and-cons-of-the-options.c.pros` must be a sequence of strings, found a scalar",
                "`decision-outcome.chosen-option` must be a mapping, found a scalar",
            ]
        );
    }

    #[test]
    fn aliases_count_as_their_values() {
        let text = "considered-options:\n  - &a A\nmap: &m {k: v}\ndecision-outcome:\n  chosen-option:\n    link: *a\n    justification: *m\n";
        let d = run_yadr("MG116", text);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("alias `*m`"), "{}", d[0].message);
    }

    #[test]
    fn nulls_are_left_to_other_rules() {
        assert!(run_yadr("MG116", "title:\ndecision-drivers: ~\nmetadata:\n").is_empty());
    }
}
