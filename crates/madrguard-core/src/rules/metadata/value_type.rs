use super::{MetadataBlock, metadata_block, root, skip_unreadable};
use crate::date::CalendarDate;
use crate::diagnostics::Severity;
use crate::formats::metadata::{FieldKind, KNOWN_FIELDS, KnownField};
use crate::formats::yaml::YamlNode;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG206",
        name: "metadata-value-type",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: ALL_FORMATS,
        summary: "Metadata values must have the expected types",
        description: "Checks metadata fields when present. In MADR documents, the front matter must be a mapping; `status` and `type` must be text; `date`, `review-date` and `last-reviewed` (the latter two are madrguard extensions, see MG207) must be calendar dates written as `YYYY-MM-DD`; `decision-makers`, `consulted`, `informed` and `tags` must be text or a list of texts. All fields are optional and unknown keys are allowed. Empty values are left to MG205. In the `metadata` of YADR documents, only `review-date` and `last-reviewed` are checked, because madrguard defines them: a text must be such a date and must not be an alias. The other fields follow the YADR schema, for which `date` is any text; MG116 checks them and reports lists and mappings as values of all fields. If the front matter or the `metadata` of a YADR document cannot be read, the check is skipped.",
        rationale: "Tools that index ADRs rely on metadata having a predictable shape.",
        valid_example: "---\nstatus: accepted\ndate: 2024-05-01\ndecision-makers: [Alice, Bob]\n---",
        invalid_example: "---\nstatus: [accepted]\ndate: 01.05.2024\ndecision-makers: {lead: Alice}\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if ctx.markdown().is_some() {
        check_front_matter(ctx, sink);
    } else {
        check_yadr_extensions(ctx, sink);
    }
}

fn check_front_matter(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = root(ctx, sink) else {
        return;
    };
    let YamlNode::Mapping { entries, .. } = root else {
        sink.report(
            ctx.finding(
                root.span(),
                format!(
                    "front matter must be a mapping of keys to values, found a {}",
                    root.type_name()
                ),
            )
            .help("write metadata as `key: value` lines"),
        );
        return;
    };
    for (field, value) in known_values(entries) {
        if let Some(message) = problem(field, value) {
            sink.report(ctx.finding(value.span(), message));
        }
    }
}

/// Checks the fields that madrguard adds to YADR. All others follow the YADR
/// schema, which `yadr-value-type` checks.
fn check_yadr_extensions(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if ctx.yadr().is_none_or(|yadr| yadr.root().is_none()) {
        return sink.skip_incomplete(ctx.path());
    }
    let entries = match metadata_block(ctx) {
        MetadataBlock::Known(Some(YamlNode::Mapping { entries, .. }), _) => entries,
        MetadataBlock::Known(..) => return sink.not_applicable(),
        MetadataBlock::Unreadable => return skip_unreadable(ctx.path(), sink),
    };
    sink.not_applicable(); // Unless one of the fields has a text.
    for (field, value) in known_values(entries) {
        // `yadr-value-type` reports values that are no text.
        if !field.extension || value.as_resolved_scalar().is_none() {
            continue;
        }
        sink.performed();
        if let Some(message) = problem(field, value) {
            sink.report(ctx.finding(value.span(), message));
        }
    }
}

/// The known fields of a mapping whose value is not null.
fn known_values(
    entries: &[(YamlNode, YamlNode)],
) -> impl Iterator<Item = (&'static KnownField, &YamlNode)> {
    entries.iter().filter_map(|(key, value)| {
        let name = key.as_scalar()?;
        let field = KNOWN_FIELDS.iter().find(|field| field.name == name)?;
        (!value.is_null()).then_some((field, value))
    })
}

/// Describes what is wrong with a value that is not null.
fn problem(field: &KnownField, value: &YamlNode) -> Option<String> {
    let name = field.name;
    match field.kind {
        FieldKind::Text => (!is_text(value))
            .then(|| format!("`{name}` must be text, found a {}", value.type_name())),
        FieldKind::Date => match value.as_scalar() {
            Some(date) if date.trim().parse::<CalendarDate>().is_ok() => None,
            Some(date) => Some(format!(
                "`{name}` must be a date in the form YYYY-MM-DD, found `{date}`"
            )),
            None => Some(format!(
                "`{name}` must be a date in the form YYYY-MM-DD, found a {}",
                value.type_name()
            )),
        },
        FieldKind::TextOrList => match value {
            YamlNode::Sequence { items, .. } => {
                items.iter().find(|item| !is_text(item)).map(|item| {
                    format!(
                        "`{name}` must be a list of texts, found an item that is a {}",
                        item.type_name()
                    )
                })
            }
            _ if is_text(value) => None,
            _ => Some(format!(
                "`{name}` must be text or a list of texts, found a {}",
                value.type_name()
            )),
        },
    }
}

fn is_text(node: &YamlNode) -> bool {
    matches!(node, YamlNode::Scalar { .. }) && !node.is_null()
}

#[cfg(test)]
mod tests {
    use crate::engine::Linter;
    use crate::formats::metadata::KNOWN_FIELDS;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{
        VALID_MADR, VALID_YADR, path, positions, run, run_yadr, yadr_config,
    };
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn valid() {
        assert!(run("MG206", VALID_MADR).is_empty());
        let text = "---\nstatus: superseded by ADR-0005\ndate: '2024-02-29'\ndecision-makers: Alice, Bob\ntags:\n  - db\ncustom: {any: thing}\n---\n# T\n";
        assert!(run("MG206", text).is_empty());
    }

    #[test]
    fn wrong_types() {
        let text = "---\nstatus: [accepted]\ndate: 01.05.2024\ndecision-makers: {lead: Alice}\ntags: [a, [b]]\n---\n# T\n";
        let d = run("MG206", text);
        assert_eq!(positions(&d), vec![(2, 9), (3, 7), (4, 18), (5, 7)]);
    }

    #[test]
    fn template_placeholder_date_is_reported() {
        let d = run(
            "MG206",
            "---\ndate: {YYYY-MM-DD when the decision was last updated}\n---\n# T\n",
        );
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn review_date_is_a_date() {
        assert!(run("MG206", "---\nreview-date: 2030-01-01\n---\n# T\n").is_empty());
        let d = run("MG206", "---\nreview-date: next year\n---\n# T\n");
        assert_eq!(positions(&d), vec![(2, 14)]);
        assert!(d[0].message.starts_with("`review-date` must be a date"));
        let d = run("MG206", "---\nlast-reviewed: done\n---\n# T\n");
        assert_eq!(positions(&d), vec![(2, 16)]);
    }

    #[test]
    fn every_known_field_is_checked() {
        for field in KNOWN_FIELDS {
            let text = format!("---\n{}: {{a: b}}\n---\n# T\n", field.name);
            let d = run("MG206", &text);
            assert_eq!(positions(&d), [(2, field.name.len() + 3)], "{text}");
            let start = format!("`{}` must be ", field.name);
            assert!(d[0].message.starts_with(&start), "{}", d[0].message);
        }
    }

    #[test]
    fn root_must_be_mapping() {
        assert_eq!(run("MG206", "---\n- a\n- b\n---\n# T\n").len(), 1);
    }

    const EXTENSIONS: [&str; 2] = ["review-date", "last-reviewed"];

    fn yadr(field: &str, value: &str) -> String {
        format!("title: T\nmetadata:\n  {field}: {value}\n")
    }

    #[test]
    fn yadr_valid() {
        assert!(run_yadr("MG206", VALID_YADR).is_empty());
        for field in EXTENSIONS {
            for value in [
                "2024-05-01",
                "'2024-02-29'",
                "\" 2024-05-01 \"",
                "&d 2024-05-01",
                "|\n    2024-05-01",
                "",
                "~",
                "null",
            ] {
                let text = yadr(field, value);
                assert!(run_yadr("MG206", &text).is_empty(), "{text}");
            }
        }
    }

    #[test]
    fn yadr_extensions_are_dates_as_in_madr() {
        for field in EXTENSIONS {
            for value in [
                "01.05.2024",
                "2024-02-30",
                "'next year'",
                "''",
                "'null'",
                ">\n    next\n    year",
            ] {
                let d = run_yadr("MG206", &yadr(field, value));
                let madr = run("MG206", &format!("---\n{field}: {value}\n---\n# T\n"));
                assert_eq!((d.len(), madr.len()), (1, 1), "{field}: {value}");
                assert_eq!(d[0].message, madr[0].message);
                assert_eq!(d[0].severity, madr[0].severity);
            }
        }
        let d = run_yadr("MG206", &yadr("review-date", "01.05.2024"));
        assert_eq!(
            d[0].message,
            "`review-date` must be a date in the form YYYY-MM-DD, found `01.05.2024`"
        );
    }

    #[test]
    fn yadr_position_after_non_ascii_text() {
        let text = "title: \u{e4}\u{1f600}\r\nmetadata: {status: \u{e4}\u{1f600}, review-date: \"\u{fc}\", last-reviewed: x}\r\n";
        let d = run_yadr("MG206", text);
        assert_eq!(positions(&d), [(2, 37), (2, 57)]);
    }

    #[test]
    fn yadr_schema_fields_are_left_to_the_schema() {
        for field in KNOWN_FIELDS.iter().filter(|field| !field.extension) {
            for value in ["01.05.2024", "[a, [b]]", "{a: b}"] {
                let text = yadr(field.name, value);
                assert!(run_yadr("MG206", &text).is_empty(), "{text}");
            }
        }
        // Only the keys of `metadata` count.
        assert!(run_yadr("MG206", "review-date: x\ntitle: T\n").is_empty());
    }

    #[test]
    fn yadr_values_have_one_finding_of_one_rule() {
        // An alias is no date, because `review-due` does not read it.
        for (value, rule) in [
            ("x", "MG206"),
            ("*date", "MG206"),
            ("[2024-05-01]", "MG116"),
            ("{a: b}", "MG116"),
            ("*list", "MG116"),
            ("*null", "MG206"),
        ] {
            for field in EXTENSIONS {
                let text = format!(
                    "x: [&date 2024-05-01, &list [a], &null ]\n{}",
                    yadr(field, value)
                );
                for other in ["MG116", "MG206"] {
                    let expected = usize::from(other == rule);
                    assert_eq!(run_yadr(other, &text).len(), expected, "{other}: {text}");
                }
            }
        }
    }

    #[test]
    fn yadr_records_what_was_judged() {
        let run = |text: &str| {
            let mut config = yadr_config();
            config.lint.select = vec!["MG206".to_owned()];
            let mut ws = Workspace::new();
            ws.add_target(SourceDocument::new(path("docs/adr/0001-test.yaml"), text));
            let linter = Linter::new(config).expect("config");
            let analysis = linter.analyze(&ws, &ResourceResults::disabled());
            (analysis.report.skipped.len(), analysis.all_skipped())
        };
        for text in [
            "title: T\n",
            "metadata:\n",
            "metadata: {date: x, review-date: }\n",
            "metadata: {review-date: 2024-05-01}\n",
        ] {
            assert_eq!(run(text), (0, false), "{text}");
        }
        // It is unknown whether there are dates.
        for text in ["title: [x\n", "metadata: x\n", "metadata: [review-date]\n"] {
            assert_eq!(run(text), (1, true), "{text}");
        }
    }
}
