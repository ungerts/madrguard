use super::{MetadataBlock, code_list, is_blank, metadata_block, skip_unreadable};
use crate::config::{FieldPolicy, FieldType};
use crate::date::CalendarDate;
use crate::diagnostics::Severity;
use crate::formats::yaml::{ScalarKind, YamlNode};
use crate::rules::{
    ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, RuleOption, Sink,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG209",
        name: "metadata-policy-violation",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: ALL_FORMATS,
        summary: "Metadata values must follow the policies of the project",
        description: "Checks the values of fields described by `metadata.fields` in the configuration, in the front matter or in the YADR `metadata`: the type (`text`, `list`, `date` as `YYYY-MM-DD`, unquoted `integer` or `boolean`), the allowed `values` (compared exactly) and the `pattern`, a regular expression that the whole value must match. For lists, values and patterns apply to every item. Absent and empty fields are left to MG208. Without configured fields the rule reports nothing. If the metadata cannot be read, the check is skipped.",
        rationale: "Reports and search over many ADRs only work if fields such as the team or the ticket are written consistently.",
        valid_example: "# with: name = \"ticket\", pattern = \"[A-Z]+-[0-9]+\"\n---\nticket: ARCH-12\n---",
        invalid_example: "# with: name = \"ticket\", pattern = \"[A-Z]+-[0-9]+\"\n---\nticket: see Jira\n---",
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
    if fields.is_empty() {
        return sink.not_applicable();
    }
    let map = match metadata_block(ctx) {
        MetadataBlock::Known(Some(map), _) => map,
        MetadataBlock::Known(None, _) => return sink.not_applicable(),
        MetadataBlock::Unreadable => return skip_unreadable(ctx.path(), sink),
    };
    sink.not_applicable(); // Unless one of the fields has a value.
    for field in fields {
        if let Some(value) = map.get(&field.name).filter(|v| !is_blank(v)) {
            sink.performed();
            check_field(ctx, field, value, sink);
        }
    }
}

fn check_field(ctx: &DocumentContext<'_>, field: &FieldPolicy, value: &YamlNode, sink: &mut Sink) {
    let name = &field.name;
    if let Some(expected) = type_problem(field, value) {
        let found = match value.as_resolved_scalar() {
            Some(text) => format!("`{text}`"),
            None => format!("a {}", value.type_name()),
        };
        sink.report(ctx.finding(
            value.span(),
            format!("metadata field `{name}` must be {expected}, found {found}"),
        ));
        return;
    }
    let items = match value {
        YamlNode::Sequence { items, .. } => items.as_slice(),
        single => std::slice::from_ref(single),
    };
    for item in items {
        let Some(text) = item.as_resolved_scalar().map(str::trim) else {
            continue;
        };
        if let Some(values) = &field.values
            && !values.iter().any(|v| v.trim() == text)
        {
            sink.report(
                ctx.finding(
                    item.span(),
                    format!("`{text}` is not an allowed value of metadata field `{name}`"),
                )
                .help(format!("allowed values: {}", code_list(values))),
            );
        } else if let Some(pattern) = &field.pattern
            && !pattern.matches(text)
        {
            sink.report(ctx.finding(
                item.span(),
                format!(
                    "`{text}` does not match the pattern `{}` of metadata field `{name}`",
                    pattern.as_str()
                ),
            ));
        }
    }
}

/// Describes the expected type if `value` does not have it.
fn type_problem(field: &FieldPolicy, value: &YamlNode) -> Option<&'static str> {
    // An alias to a list or mapping does not tell what it refers to.
    if matches!(value, YamlNode::Alias { value: None, .. }) {
        return None;
    }
    let scalar = value.as_resolved_scalar().map(str::trim);
    let plain = !matches!(
        value,
        YamlNode::Scalar { kind, .. } if *kind != ScalarKind::Plain
    );
    let is_list = matches!(
        value,
        YamlNode::Sequence { items, .. }
            if !items.iter().any(|i| matches!(i, YamlNode::Sequence { .. } | YamlNode::Mapping { .. }))
    );
    let (ok, expected) = match field.field_type {
        Some(FieldType::Text) => (scalar.is_some(), "a text"),
        Some(FieldType::List) => (is_list, "a list of texts"),
        Some(FieldType::Date) => (
            scalar.is_some_and(|s| s.parse::<CalendarDate>().is_ok()),
            "a date in the form YYYY-MM-DD",
        ),
        Some(FieldType::Integer) => (plain && scalar.is_some_and(is_integer), "an integer"),
        Some(FieldType::Boolean) => (
            plain
                && scalar.is_some_and(|s| {
                    matches!(s, "true" | "True" | "TRUE" | "false" | "False" | "FALSE")
                }),
            "`true` or `false`",
        ),
        // Values and patterns need texts to compare with.
        None if field.values.is_some() || field.pattern.is_some() => {
            (scalar.is_some() || is_list, "a text or a list of texts")
        }
        None => (true, ""),
    };
    (!ok).then_some(expected)
}

fn is_integer(s: &str) -> bool {
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::diagnostics::Diagnostic;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, positions, run_workspace, yadr_config};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    fn run_at(file: &str, field: &str, text: &str) -> Vec<Diagnostic> {
        let policy =
            Config::from_toml_str(&format!("[[metadata.fields]]\nname = \"f\"\n{field}\n"))
                .expect("valid policy");
        let mut config = yadr_config();
        config.metadata = policy.metadata;
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path(file), text));
        run_workspace("MG209", &ws, config, &ResourceResults::disabled())
    }

    fn run(field: &str, value: &str) -> Vec<Diagnostic> {
        let text = format!("---\nf: {value}\n---\n# T\n");
        run_at("docs/adr/0001-test.md", field, &text)
    }

    #[test]
    fn types() {
        for (kind, good, bad) in [
            ("text", vec!["a", "'1'", "5"], vec!["[a]", "{a: b}"]),
            ("list", vec!["[a, b]"], vec!["a", "{a: b}", "[a, [b]]"]),
            (
                "date",
                vec!["2024-02-29", "'2024-02-29'"],
                vec!["2023-02-29", "soon", "[2024-01-01]"],
            ),
            ("integer", vec!["5", "-12"], vec!["5.5", "'5'", "five", "+"]),
            ("boolean", vec!["true", "False"], vec!["yes", "'true'", "1"]),
        ] {
            let field = format!("type = \"{kind}\"");
            for value in good {
                assert!(run(&field, value).is_empty(), "{kind}: {value}");
            }
            for value in bad {
                assert_eq!(
                    positions(&run(&field, value)),
                    vec![(2, 4)],
                    "{kind}: {value}"
                );
            }
        }
        assert_eq!(
            run("type = \"integer\"", "five")[0].message,
            "metadata field `f` must be an integer, found `five`"
        );
        assert!(run("", "{a: b}").is_empty());
    }

    #[test]
    fn allowed_values() {
        let field = "values = [\"web\", \"api\"]";
        assert!(run(field, "web").is_empty());
        assert!(run(field, "[api, 'web']").is_empty());
        let d = run(field, "[api, Web]");
        assert_eq!(positions(&d), vec![(2, 10)]);
        assert_eq!(
            d[0].message,
            "`Web` is not an allowed value of metadata field `f`"
        );
        assert_eq!(d[0].help.as_deref(), Some("allowed values: `web`, `api`"));
        assert_eq!(run(field, "{web: x}").len(), 1);
    }

    #[test]
    fn patterns() {
        let field = "pattern = \"[A-Z]+-[0-9]+\"";
        assert!(run(field, "ARCH-12").is_empty());
        for value in ["see ARCH-12", "ARCH-12b", "arch-12"] {
            assert_eq!(run(field, value).len(), 1, "{value}");
        }
        assert_eq!(run(field, "[A-1, \u{e4}, B-2, x]").len(), 2);
    }

    #[test]
    fn absent_and_empty_fields_are_left_to_mg208() {
        for value in ["", "~", "''", "[]"] {
            assert!(run("type = \"date\"", value).is_empty(), "{value}");
        }
        assert!(run_at("docs/adr/0001-test.md", "type = \"date\"", "# T\n").is_empty());
    }

    #[test]
    fn yadr() {
        let text = "title: T\nmetadata:\n  f: see Jira\n";
        let d = run_at(
            "docs/adr/0001-test.yaml",
            "pattern = \"[A-Z]+-[0-9]+\"",
            text,
        );
        assert_eq!(positions(&d), vec![(3, 6)]);
    }
}
