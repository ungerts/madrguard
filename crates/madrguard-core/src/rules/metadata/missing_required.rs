use super::{MetadataBlock, code_list, is_blank, metadata_block, skip_unreadable};
use crate::config::FieldPolicy;
use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
use crate::rules::{
    ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, RuleOption, Sink,
    UNKNOWN_PATH,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG208",
        name: "missing-required-metadata",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: ALL_FORMATS,
        summary: "Metadata fields required by the project must be present",
        description: "Reports fields that `metadata.fields` in the configuration declares as required and that are absent or empty (no value, an empty text or an empty list) in the front matter or in the YADR `metadata`. A field is required for every ADR (`required = true`) or under conditions (`required_when`): for certain statuses, for certain paths, or for both together. Without configured fields the rule reports nothing. If the metadata cannot be read, the check is skipped.",
        rationale: "Teams rely on metadata such as an owner or a ticket reference to find and maintain decisions; MADR itself makes all metadata optional.",
        valid_example: "# with: name = \"team\", required = true\n---\nstatus: accepted\nteam: platform\n---",
        invalid_example: "# with: name = \"team\", required = true\n---\nstatus: accepted\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "metadata.fields",
            description: "Policies for metadata fields: `name`, `required`, `required_when`, `type`, `values`, `pattern`.",
        }],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let fields = &ctx.config.metadata.fields;
    if !fields
        .iter()
        .any(|f| f.required || f.required_when.is_some())
    {
        return sink.not_applicable();
    }
    let (map, place) = match metadata_block(ctx) {
        MetadataBlock::Known(map, place) => (map, place),
        // The status is unknown too, so conditions cannot be decided.
        MetadataBlock::Unreadable => return skip_unreadable(ctx.path(), sink),
    };
    let status = ctx.adr().metadata.status.as_ref().map(|s| s.value.as_str());
    for (field, condition) in fields.iter().zip(&ctx.matchers.required_when) {
        let required = match condition {
            Some(when) => when.decide(status, ctx.known_path()),
            None if field.required => Some(true),
            None => continue,
        };
        let name = &field.name;
        let problem = match entry(map, name) {
            Some((_, value)) if !is_blank(value) => None,
            Some((key, _)) => Some((key.span(), "is empty")),
            None => Some((place, "is missing")),
        };
        let (span, problem) = match (required, problem) {
            (Some(true), Some(problem)) => problem,
            (Some(false), _) | (_, None) => {
                sink.performed();
                continue;
            }
            (None, Some((span, _))) => {
                sink.skip(
                    ctx.path().clone(),
                    Some(span),
                    format!(
                        "{UNKNOWN_PATH}, but decides whether metadata field `{name}` is required"
                    ),
                );
                continue;
            }
        };
        let place = ctx.for_format("the front matter", "`metadata`");
        let mut help = format!("add `{name}: <value>` to {place}");
        if let Some(values) = &field.values {
            help.push_str(&format!("; allowed values: {}", code_list(values)));
        }
        let finding = ctx
            .finding(span, format!("required metadata field `{name}` {problem}"))
            .help(help);
        sink.report(match explain(field) {
            Some(text) => finding.explanation(text),
            None => finding,
        });
    }
}

fn entry<'a>(map: Option<&'a YamlNode>, name: &str) -> Option<&'a (YamlNode, YamlNode)> {
    match map? {
        YamlNode::Mapping { entries, .. } => {
            entries.iter().find(|(k, _)| k.as_scalar() == Some(name))
        }
        _ => None,
    }
}

/// Names the conditions of a conditionally required field.
fn explain(field: &FieldPolicy) -> Option<String> {
    let when = field.required_when.as_ref()?;
    let mut parts = Vec::new();
    if !when.status.is_empty() {
        parts.push(format!("status {}", code_list(&when.status)));
    }
    if !when.paths.is_empty() {
        parts.push(format!("path {}", code_list(&when.paths)));
    }
    Some(format!(
        "The configuration requires `{}` for {}.",
        field.name,
        parts.join(" and ")
    ))
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::diagnostics::Report;
    use crate::engine::Linter;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{VALID_YADR, path, positions, yadr_config};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    const TEAM: &str = "name = \"team\"\nrequired = true\nvalues = [\"platform\", \"web\"]";

    fn run_at(file: &str, field: &str, text: &str) -> Report {
        let policy = Config::from_toml_str(&format!("[[metadata.fields]]\n{field}\n"))
            .expect("valid policy");
        let mut config = yadr_config();
        config.metadata = policy.metadata;
        config.lint.select = vec!["MG208".to_owned()];
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path(file), text));
        Linter::new(config)
            .expect("config")
            .check_workspace(&ws, &ResourceResults::disabled())
    }

    #[test]
    fn conditions_on_an_unknown_path() {
        let run = |field: &str, label: &str, text: &str| {
            let policy = Config::from_toml_str(&format!("[[metadata.fields]]\n{field}\n"))
                .expect("valid policy");
            let mut config = yadr_config();
            config.metadata = policy.metadata;
            config.lint.select = vec!["MG208".to_owned()];
            let mut ws = Workspace::new();
            ws.add_target(SourceDocument::without_path(path(label), text));
            Linter::new(config)
                .expect("config")
                .analyze(&ws, &ResourceResults::disabled())
        };
        // The pattern matches the label, which says nothing about the document.
        let by_path =
            "name = \"team\"\nrequired_when = { status = [\"accepted\"], paths = [\"**\"] }";
        let documents = [
            ("stdin.md", "---\nstatus: accepted\n---\n# T\n"),
            ("stdin.yaml", VALID_YADR),
        ];
        for (label, text) in documents {
            let analysis = run(by_path, label, text);
            assert!(analysis.report.diagnostics.is_empty());
            assert!(analysis.all_skipped());
            let reasons: Vec<_> = analysis.report.skipped.iter().map(|s| &s.reason).collect();
            assert_eq!(
                reasons,
                [
                    "the path of the document is unknown, but decides whether metadata field `team` is required"
                ]
            );
            // The path does not matter.
            for unconditional in [
                "required = true",
                "required_when = { status = [\"accepted\"] }",
            ] {
                let analysis = run(&format!("name = \"team\"\n{unconditional}"), label, text);
                assert_eq!(analysis.report.diagnostics.len(), 1);
                assert!(analysis.report.skipped.is_empty());
            }
            for text in [
                text.replace("status: accepted", "status: accepted\nteam: x")
                    .replace("  status: accepted\nteam", "  status: accepted\n  team"),
                text.replace("accepted", "proposed"),
            ] {
                let analysis = run(by_path, label, &text);
                assert!(analysis.report.diagnostics.is_empty(), "{text}");
                assert!(analysis.report.skipped.is_empty(), "{text}");
                assert!(!analysis.all_skipped());
            }
        }
    }

    fn run(field: &str, text: &str) -> Report {
        run_at("docs/adr/0001-test.md", field, text)
    }

    #[test]
    fn present_absent_and_empty() {
        let ok = run(TEAM, "---\nteam: web\n---\n# T\n");
        assert!(ok.diagnostics.is_empty() && ok.skipped.is_empty());

        let report = run(
            TEAM,
            "---\r\nx: \u{e4}\r\nstatus: accepted\r\n---\r\n# T\r\n",
        );
        assert_eq!(positions(&report.diagnostics), vec![(2, 1)]);
        let d = &report.diagnostics[0];
        assert_eq!(d.message, "required metadata field `team` is missing");
        assert_eq!(
            d.help.as_deref(),
            Some("add `team: <value>` to the front matter; allowed values: `platform`, `web`")
        );
        for value in ["", "~", "\"\"", "[]", "[\"\"]"] {
            let report = run(TEAM, &format!("---\nx: 1\nteam: {value}\n---\n# T\n"));
            assert_eq!(positions(&report.diagnostics), vec![(3, 1)], "{value}");
            assert!(report.diagnostics[0].message.ends_with("is empty"));
        }
    }

    #[test]
    fn documents_without_front_matter() {
        for text in ["# T\n", "", "---\n---\n# T\n", "---\n# comment\n---\n# T\n"] {
            let report = run(TEAM, text);
            assert_eq!(positions(&report.diagnostics), vec![(1, 1)], "{text:?}");
        }
    }

    #[test]
    fn unreadable_metadata_is_skipped() {
        for text in [
            "---\na: [\n---\n# T\n",
            "---\n- a\n---\n# T\n",
            "---\na: b\n# T\n",
        ] {
            let report = run(TEAM, text);
            assert!(report.diagnostics.is_empty(), "{text:?}");
            assert_eq!(report.skipped.len(), 1, "{text:?}");
        }
    }

    #[test]
    fn conditions() {
        let field = "name = \"ticket\"\nrequired_when = { status = [\"accepted\"], paths = [\"docs/web/**\"] }";
        let accepted = "---\nstatus: accepted\n---\n# T\n";
        let count = |file: &str, text: &str| run_at(file, field, text).diagnostics.len();
        assert_eq!(count("docs/web/0001-a.md", accepted), 1);
        assert_eq!(count("docs/api/0001-a.md", accepted), 0);
        assert_eq!(
            count("docs/web/0001-a.md", "---\nstatus: proposed\n---\n# T\n"),
            0
        );
        assert_eq!(count("docs/web/0001-a.md", "# T\n"), 0);
        assert_eq!(
            run_at("docs/web/0001-a.md", field, accepted).diagnostics[0]
                .explanation
                .as_deref(),
            Some(
                "The configuration requires `ticket` for status `accepted` and path `docs/web/**`."
            )
        );
    }

    #[test]
    fn every_field_has_its_own_condition() {
        let fields = "name = \"a\"\nrequired_when = { paths = [\"docs/web/**\"] }\n\
             [[metadata.fields]]\nname = \"b\"\n\
             [[metadata.fields]]\nname = \"c\"\nrequired = true\n\
             [[metadata.fields]]\nname = \"d\"\nrequired_when = { paths = [\"x/**\", \"docs/api/*\"] }";
        let missing = |file: &str| -> Vec<String> {
            run_at(file, fields, "# T\n")
                .diagnostics
                .into_iter()
                .map(|d| d.message)
                .collect()
        };
        let message = |name: &str| format!("required metadata field `{name}` is missing");
        assert_eq!(missing("docs/web/0001-a.md"), ["a", "c"].map(message));
        assert_eq!(missing("docs/api/0001-a.md"), ["c", "d"].map(message));
        assert_eq!(missing("docs/0001-a.md"), ["c"].map(message));
    }

    #[test]
    fn yadr() {
        let file = "docs/adr/0001-test.yaml";
        let report = run_at(file, TEAM, VALID_YADR);
        assert_eq!(positions(&report.diagnostics), vec![(3, 3)]);
        assert!(
            report.diagnostics[0]
                .help
                .as_deref()
                .is_some_and(|h| h.contains("`metadata`"))
        );
        let text = VALID_YADR.replace("  status:", "  team: web\n  status:");
        assert!(run_at(file, TEAM, &text).diagnostics.is_empty());
        assert_eq!(run_at(file, TEAM, "title: T\n").diagnostics.len(), 1);
        let broken = run_at(file, TEAM, "title: [\n");
        assert!(broken.diagnostics.is_empty());
        assert_eq!(broken.skipped.len(), 1);
    }
}
