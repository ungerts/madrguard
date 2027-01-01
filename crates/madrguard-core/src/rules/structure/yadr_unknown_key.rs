use crate::diagnostics::Severity;
use crate::formats::yadr::schema::{self, LEGACY_KEYS, Visit};
use crate::formats::yaml::YamlNode;
use crate::rules::{
    Category, Check, DocumentContext, Needs, Rule, RuleMeta, RuleOption, Sink, YADR_ONLY,
};
use crate::text::edit_distance;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG115",
        name: "yadr-unknown-key",
        category: Category::Structure,
        default_severity: Severity::Warning,
        formats: YADR_ONLY,
        summary: "YADR documents should only use keys defined by the YADR schema",
        description: "Reports keys that the YADR schema (adr/yadr 0.1.0) does not define, at the top level and inside `metadata`, `decision-outcome`, `chosen-option`, `consequences` and the entries of `pros-and-cons-of-the-options`. The option IDs that key `pros-and-cons-of-the-options` are free. A key that belongs to another mapping (such as a top-level `confirmation`, which belongs in `decision-outcome`) is reported with its place; otherwise a close known key is suggested. The keys `good` and `bad` of the YADR bare template are reported with the schema names `positive` and `negative`; they are still read as consequences. `review-date` and `last-reviewed` in `metadata`, which are not in the schema, are accepted (see MG207), and so are the `metadata` fields configured in `metadata.fields`.",
        rationale: "A misspelled key (`decision-driver`, `consequence`) is silently ignored by tools, so the element looks missing or the content is lost.",
        valid_example: "metadata:\n  decision-makers: Alice",
        invalid_example: "metadata:\n  decision-maker: Alice",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "metadata.fields",
            description: "Project-specific metadata fields; their names are accepted in `metadata`.",
        }],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = ctx.yadr().and_then(|y| y.root()) else {
        return sink.skip_incomplete(ctx.path());
    };
    if matches!(root, YamlNode::Mapping { entries, .. } if entries.is_empty()) {
        return sink.not_applicable();
    }
    schema::walk(root, &mut |visit| {
        let Visit::Unknown { parent, key, known } = visit else {
            return;
        };
        // The project extends the metadata with its own fields.
        if parent == "metadata"
            && key.as_scalar().is_some_and(|k| {
                let fields = &ctx.config.metadata.fields;
                fields.iter().any(|f| f.name == k)
            })
        {
            return;
        }
        let place = if parent.is_empty() {
            "at the top level".to_owned()
        } else {
            format!("in `{parent}`")
        };
        let Some(name) = key.as_scalar() else {
            sink.report(ctx.finding(
                key.span(),
                format!("keys {place} must be strings, found a {}", key.type_name()),
            ));
            return;
        };
        let legacy = LEGACY_KEYS
            .iter()
            .find(|(old, _)| *old == name && known.iter().any(|f| f.key == "neutral"))
            .map(|(_, new)| *new);
        let finding = ctx.finding(key.span(), format!("unknown key `{name}` {place}"));
        let elsewhere = schema::locate(name).filter(|p| *p != parent);
        let finding = match (legacy, elsewhere) {
            (Some(new), _) => finding.help(format!(
                "the YADR schema calls it `{new}` (the bare template uses `{name}`)"
            )),
            (None, Some(path)) => finding.help(if path.is_empty() {
                format!("`{name}` belongs at the top level")
            } else {
                format!("`{name}` belongs in `{path}`")
            }),
            (None, None) => {
                let close = known
                    .iter()
                    .map(|f| (edit_distance(name, f.key), f.key))
                    .filter(|(d, _)| *d <= 3)
                    .min();
                match close {
                    Some((_, k)) => finding.help(format!("did you mean `{k}`?")),
                    None => finding.help(format!(
                        "known keys: {}",
                        known
                            .iter()
                            .map(|f| format!("`{}`", f.key))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
        };
        sink.report(finding);
    });
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{
        VALID_YADR, path, positions, run_workspace, run_yadr, yadr_config,
    };
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn valid() {
        assert!(run_yadr("MG115", VALID_YADR).is_empty());
    }

    #[test]
    fn review_keys_are_accepted() {
        let text =
            "title: T\nmetadata:\n  review-date: \"2030-01-01\"\n  last-reviewed: \"2030-01-02\"\n";
        assert!(run_yadr("MG115", text).is_empty());
    }

    #[test]
    fn configured_metadata_fields_are_accepted() {
        let policy =
            Config::from_toml_str("[[metadata.fields]]\nname = \"team\"\n").expect("valid");
        let mut config = yadr_config();
        config.metadata = policy.metadata;
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("docs/adr/0001-test.yaml"),
            "title: T\nteam: a\nmetadata:\n  team: a\n  owner: b\n",
        ));
        let d = run_workspace("MG115", &ws, config, &ResourceResults::disabled());
        assert_eq!(positions(&d), vec![(2, 1), (5, 3)]);
    }

    #[test]
    fn misspelled_keys_with_suggestions() {
        let text = "title: T\ndecision-driver: [x]\nmetadata:\n  stauts: proposed\n  owner: me\n";
        let d = run_yadr("MG115", text);
        assert_eq!(positions(&d), vec![(2, 1), (4, 3), (5, 3)]);
        assert_eq!(
            d[0].help.as_deref(),
            Some("did you mean `decision-drivers`?")
        );
        assert_eq!(d[1].help.as_deref(), Some("did you mean `status`?"));
        assert!(
            d[2].help
                .as_deref()
                .is_some_and(|h| h.starts_with("known keys:"))
        );
        assert!(d[1].message.contains("in `metadata`"));
    }

    #[test]
    fn option_ids_are_free_but_their_keys_are_checked() {
        let text = "pros-and-cons-of-the-options:\n  anything:\n    pros: []\n    cons: []\n    proz: []\n";
        let d = run_yadr("MG115", text);
        assert_eq!(positions(&d), vec![(5, 5)]);
        assert!(
            d[0].message
                .contains("pros-and-cons-of-the-options.anything")
        );
    }

    #[test]
    fn bare_template_consequence_keys() {
        let text =
            "decision-outcome:\n  consequences:\n    good: [x]\n    neutral: []\n    bad: [y]\n";
        let d = run_yadr("MG115", text);
        assert_eq!(positions(&d), vec![(3, 5), (5, 5)]);
        assert!(
            d[0].help
                .as_deref()
                .is_some_and(|h| h.contains("`positive`"))
        );
        assert!(
            d[1].help
                .as_deref()
                .is_some_and(|h| h.contains("`negative`"))
        );
    }

    #[test]
    fn keys_in_the_wrong_mapping() {
        let text = "confirmation: survey\ndecision-outcome:\n  title: T\n";
        let d = run_yadr("MG115", text);
        assert_eq!(positions(&d), vec![(1, 1), (3, 3)]);
        assert_eq!(
            d[0].help.as_deref(),
            Some("`confirmation` belongs in `decision-outcome`")
        );
        assert_eq!(
            d[1].help.as_deref(),
            Some("`title` belongs at the top level")
        );
    }

    #[test]
    fn non_string_keys() {
        let d = run_yadr("MG115", "? [a, b]\n: x\n");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("must be strings"));
    }
}
