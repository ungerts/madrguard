use super::{classified, noun, unresolved};
use crate::diagnostics::Severity;
use crate::links::LinkTarget;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG304",
        name: "nonportable-path",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "Links must not use machine-specific file system paths",
        description: "Reports links and images that use drive letters (`C:\\...`), UNC paths (`\\\\server\\share`), `file:` URLs, home-directory paths (`~/...`) or backslashes as path separators. These work on one machine or operating system only. Paths starting with `/` are project-root-relative and checked by MG303. In YADR documents, Markdown links in string values are checked; a link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "Absolute and platform-specific paths break for every other reader of the ADR.",
        valid_example: "The benchmark is in [results.csv](results.csv).",
        invalid_example: "The benchmark is in [results.csv](C:\\Users\\alice\\results.csv).",
        madrlint: &["MADR12d"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    sink.not_applicable(); // Unless there is a link with a path.
    if !unresolved(ctx).is_empty() {
        // How a path is written does not depend on where the document is.
        sink.performed();
    }
    for (link, target) in classified(ctx) {
        match target {
            LinkTarget::NonPortable(kind) => sink.report(
                ctx.finding(
                    link.span,
                    format!(
                        "{} target `{}` is {}",
                        noun(link),
                        link.destination,
                        kind.describe()
                    ),
                )
                .help("use a path relative to the ADR with `/` as separator"),
            ),
            LinkTarget::Local { .. } | LinkTarget::OutsideProject(_) => sink.performed(),
            // No path: a URL, a heading of the document, or nothing at all.
            LinkTarget::External(_) | LinkTarget::Fragment(_) | LinkTarget::Unchecked => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::Linter;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, positions, run, yadr_config};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    /// Whether MG304 judges a link: together with a check that is always
    /// skipped here (MG503), only a performed check prevents `all_skipped`.
    fn judges(document: SourceDocument) -> bool {
        let mut config = yadr_config();
        config.lint.select = vec!["MG304".to_owned(), "MG503".to_owned()];
        let mut ws = Workspace::new();
        ws.add_target(document);
        let linter = Linter::new(config).expect("config");
        let analysis = linter.analyze(&ws, &ResourceResults::disabled());
        assert!(analysis.report.skipped.iter().all(|s| s.rule_id == "MG503"));
        !analysis.all_skipped()
    }

    #[test]
    fn only_links_with_a_path_are_judged() {
        let cases = [
            // Portable, whether or not the target exists or can be resolved.
            ("[a](x.md)", true),
            ("![a](../b.png)", true),
            ("[a](x.md#y)", true),
            ("[a](/x.md)", true),
            ("[a](../../../x.md)", true),
            ("[a](/../x.md)", true),
            // Not portable.
            ("[a](C:/x.csv)", true),
            ("[a](file:///etc/hosts)", true),
            ("![a](<images\\a.png>)", true),
            ("[a](~/x.md)", true),
            // No path.
            ("text", false),
            ("[a](https://example.org/x) <http://example.org>", false),
            ("[a](#heading)", false),
            ("[a](mailto:a@example.org) [b](tel:123)", false),
            ("[a](//example.org/x)", false),
            ("[a]()", false),
            // One of several links is enough.
            ("[a](https://example.org) [b](#c) [d](x.md)", true),
        ];
        for (links, expected) in cases {
            for (name, text) in [
                ("adr/0001-a.md", format!("{links}\n")),
                ("adr/0001-a.yaml", format!("more-information: '{links}'\n")),
            ] {
                let name = path(name);
                let known = SourceDocument::new(name.clone(), text.as_str());
                assert_eq!(judges(known), expected, "{name}: {links}");
                let unknown = SourceDocument::without_path(name.clone(), text.as_str());
                assert_eq!(judges(unknown), expected, "{name}, no path: {links}");
            }
        }
    }

    #[test]
    fn valid() {
        assert!(
            run(
                "MG304",
                "[a](x.md) [b](/README.md) [c](https://example.org)\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn non_portable_variants() {
        let text = "[a](C:\\x.csv)\n[b](<\\\\srv\\share\\x>)\n[c](file:///etc/hosts)\n[d](~/notes.md)\n![e](<images\\a.png>)\n";
        assert_eq!(
            positions(&run("MG304", text)),
            vec![(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]
        );
    }

    #[test]
    fn yadr_string_values() {
        use crate::rules::testing::{positions, run_yadr};
        let d = run_yadr("MG304", "more-information: \"[a](file:///etc/x)\"\n");
        assert_eq!(positions(&d), vec![(1, 20)]);
    }
}
