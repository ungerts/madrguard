use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
use crate::rules::{Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink, YADR_ONLY};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG114",
        name: "yadr-syntax",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: YADR_ONLY,
        summary: "A YADR document must be one valid YAML mapping with unique keys",
        description: "Reports YADR documents that are not valid YAML, are empty, whose root is not a mapping, that contain more than one YAML document, or that repeat a key in the same mapping. When the document cannot be read, format-independent rules are skipped instead of reporting every element as missing.",
        rationale: "A document that YAML tools cannot load, or load differently, cannot be validated or rendered reliably. YAML requires unique keys, but many loaders silently keep one of the values.",
        valid_example: "title: Use PostgreSQL\nconsidered-options:\n  - &postgresql PostgreSQL",
        invalid_example: "title: Use PostgreSQL\ntitle: Use MongoDB\nconsidered-options: [PostgreSQL",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(syntax) = ctx.yadr() else { return };
    let yaml = &syntax.yaml;
    if let Some(error) = &yaml.error {
        sink.report(
            ctx.finding(error.span, format!("invalid YAML: {}", error.message))
                .help("fix the YAML syntax; the document was not analyzed further"),
        );
        return;
    }
    let Some(root) = &yaml.root else {
        sink.report(
            ctx.finding(Span::empty(0), "the YADR document is empty")
                .help("start from the YADR template with `title`, `context-and-problem-statement`, `considered-options` and `decision-outcome`"),
        );
        return;
    };
    if !matches!(root, YamlNode::Mapping { .. }) {
        sink.report(
            ctx.finding(
                root.span(),
                format!(
                    "the YADR document must be a mapping, found a {}",
                    root.type_name()
                ),
            )
            .help("write the ADR as `key: value` pairs, such as `title: Use PostgreSQL`"),
        );
        return;
    }
    if yaml.multiple_documents {
        sink.report(
            ctx.finding(
                Span::empty(0),
                "the file contains more than one YAML document; only the first is analyzed",
            )
            .help("keep one ADR per file"),
        );
    }
    root.walk_duplicate_keys(&mut |name, key, first| {
        sink.report(
            ctx.finding(key, format!("duplicate key `{name}`"))
                .help("remove one of the entries")
                .related(ctx.path().clone(), Some(first), "first defined here"),
        );
    });
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{VALID_YADR, positions, run, run_yadr};

    #[test]
    fn valid() {
        assert!(run_yadr("MG114", VALID_YADR).is_empty());
    }

    #[test]
    fn syntax_error_is_reported_once() {
        let d = run_yadr("MG114", "title: T\nconsidered-options: [A\n");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.starts_with("invalid YAML"));
    }

    #[test]
    fn empty_and_non_mapping_documents() {
        assert_eq!(
            run_yadr("MG114", "")[0].message,
            "the YADR document is empty"
        );
        assert_eq!(run_yadr("MG114", "# only a comment\n").len(), 1);
        let d = run_yadr("MG114", "- a\n- b\n");
        assert!(
            d[0].message.contains("found a sequence"),
            "{}",
            d[0].message
        );
        assert_eq!(positions(&d), vec![(1, 1)]);
    }

    #[test]
    fn duplicate_keys_at_any_level() {
        let text =
            "title: A\ntitle: B\ndecision-outcome:\n  chosen-option:\n    link: x\n    link: y\n";
        let d = run_yadr("MG114", text);
        assert_eq!(positions(&d), vec![(2, 1), (6, 5)]);
        assert_eq!(d[0].related[0].location.start.map(|p| p.line), Some(1));
    }

    #[test]
    fn threefold_key_in_nested_mapping_refers_to_the_first() {
        let text = "a:\n  - x: 1\n    'x': 2\n    x: 3\n";
        let d = run_yadr("MG114", text);
        assert_eq!(positions(&d), vec![(3, 5), (4, 5)]);
        for finding in &d {
            assert_eq!(finding.message, "duplicate key `x`");
            let first = finding.related[0]
                .location
                .start
                .map(|p| (p.line, p.column));
            assert_eq!(first, Some((2, 5)));
        }
    }

    #[test]
    fn multiple_documents() {
        let d = run_yadr("MG114", "title: A\n---\ntitle: B\n");
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("more than one YAML document"));
    }

    #[test]
    fn crlf_and_unicode() {
        assert!(run_yadr("MG114", "title: Zürich\r\ntags: [ä, ö]\r\n").is_empty());
    }

    #[test]
    fn markdown_is_not_checked() {
        assert!(run("MG114", "# T\n").is_empty());
    }
}
