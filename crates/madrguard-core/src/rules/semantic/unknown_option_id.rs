use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
use crate::model::{normalize_title, titles_match};
use crate::rules::{Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink, YADR_ONLY};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG602",
        name: "unknown-option-id",
        category: Category::Semantic,
        default_severity: Severity::Warning,
        formats: YADR_ONLY,
        summary: "Pros and cons must belong to a considered option",
        description: "Reports keys of `pros-and-cons-of-the-options` in YADR documents that match no considered option. Option IDs are the YAML anchors of the `considered-options` items (`- &postgresql PostgreSQL` has the ID `postgresql`). As the YADR templates allow, a key may also be an option title, compared like the chosen option in MG601. Not applicable without a `considered-options` sequence or without such keys.",
        rationale: "Pros and cons that cannot be matched to an option are easy to misread, and usually come from a renamed option or a typo.",
        valid_example: "considered-options:\n  - &postgresql PostgreSQL\npros-and-cons-of-the-options:\n  postgresql:\n    pros: [mature]\n    cons: []",
        invalid_example: "considered-options:\n  - &postgresql PostgreSQL\npros-and-cons-of-the-options:\n  postgres:\n    pros: [mature]\n    cons: []",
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
    let (Some(YamlNode::Sequence { items, span, .. }), Some(YamlNode::Mapping { entries, .. })) = (
        root.get("considered-options"),
        root.get("pros-and-cons-of-the-options"),
    ) else {
        return sink.not_applicable();
    };
    let ids: Vec<&str> = items.iter().filter_map(YamlNode::anchor).collect();
    let titles: Vec<String> = items
        .iter()
        .filter_map(YamlNode::as_resolved_scalar)
        .map(normalize_title)
        .collect();
    sink.not_applicable(); // Unless there is a key with a text.
    for (key, _) in entries {
        let Some(id) = key.as_scalar() else { continue };
        sink.performed();
        let title = normalize_title(id);
        if ids.contains(&id)
            || (!title.is_empty() && titles.iter().any(|t| titles_match(t, &title)))
        {
            continue;
        }
        let help = if ids.is_empty() {
            format!("give the option an anchor in `considered-options`, such as `- &{id} <title>`")
        } else {
            format!(
                "use the ID of a considered option ({}), or anchor the option with `&{id}`",
                ids.iter()
                    .map(|i| format!("`{i}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        sink.report(
            ctx.finding(
                key.span(),
                format!(
                    "`{id}` in `pros-and-cons-of-the-options` is not the ID of a considered option"
                ),
            )
            .help(help)
            .related(ctx.path().clone(), Some(*span), "considered options"),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_YADR, positions, run_yadr};

    #[test]
    fn valid() {
        assert!(run_yadr("MG602", VALID_YADR).is_empty());
    }

    #[test]
    fn unknown_ids() {
        let text = "considered-options:\n  - &pg PostgreSQL\n  - &mongo !!str MongoDB\npros-and-cons-of-the-options:\n  pg: {}\n  postgres: {}\n  mongo: {}\n";
        let d = run_yadr("MG602", text);
        assert_eq!(positions(&d), vec![(6, 3)]);
        assert!(
            d[0].help
                .as_deref()
                .is_some_and(|h| h.contains("`pg`, `mongo`"))
        );
    }

    #[test]
    fn titles_are_accepted_as_keys() {
        let text = "considered-options:\n  - PostgreSQL\n  - YAML <!-- option 2 -->\npros-and-cons-of-the-options:\n  PostgreSQL: {}\n  YAML: {}\n  Mongo: {}\n";
        let d = run_yadr("MG602", text);
        assert_eq!(positions(&d), vec![(7, 3)]);
        assert!(
            d[0].help
                .as_deref()
                .is_some_and(|h| h.contains("`- &Mongo <title>`"))
        );
    }

    #[test]
    fn skipped_without_options() {
        assert!(run_yadr("MG602", "pros-and-cons-of-the-options:\n  a: {}\n").is_empty());
    }
}
