use super::{classified, skip_unresolved, unresolved};
use crate::diagnostics::Severity;
use crate::formats::madr::MarkdownSyntax;
use crate::links::LinkTarget;
use crate::resources::Requirements;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};
use crate::source::RelPath;
use crate::workspace::Existence;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG302",
        name: "invalid-anchor",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "Anchor links must refer to existing headings",
        description: "Reports `#fragment` links that match no heading anchor or HTML `id`/`name` attribute, in the ADR itself or in the linked Markdown file. Anchors are derived from headings as on GitHub: lowercase, punctuation removed, spaces become hyphens, letters outside ASCII are kept, and repeated headings get `-1`, `-2`, ... suffixes. Anchors in non-Markdown targets are not checked. A missing target file is reported by MG301/MG303 instead. In YADR documents, Markdown links in string values are checked against Markdown targets; same-document fragments are skipped, because YADR documents define no anchors. A link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "A broken anchor silently drops readers at the top of the page instead of the referenced section.",
        valid_example: "The options are listed in [Considered Options](#considered-options).\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB",
        invalid_example: "The options are listed in [Considered Options](#considered-option).\n\n## Considered Options\n\n* PostgreSQL\n* MongoDB",
        madrlint: &["MADR12b"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Document(needs),
};

fn is_markdown(path: &RelPath) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

fn needs(ctx: &DocumentContext<'_>, requirements: &mut Requirements) {
    for (_, target) in classified(ctx) {
        if let LinkTarget::Local {
            path,
            anchor: Some(_),
            ..
        } = target
            && is_markdown(&path)
            && !ctx.workspace.has_document(&path)
            && ctx.workspace.existence(&path) != Existence::Missing
        {
            requirements.documents.insert(path);
        }
    }
}

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    let own = ctx.markdown();
    sink.not_applicable(); // Unless there is a link with an anchor.
    for (link, target) in unresolved(ctx) {
        // Only the last segment matters here, and it is independent of the
        // directory.
        let name = target.path.rsplit('/').next().unwrap_or_default();
        if target.anchor.is_some() && RelPath::new(name).is_ok_and(|p| is_markdown(&p)) {
            skip_unresolved(ctx, sink, link);
        }
    }
    for (link, target) in classified(ctx) {
        let (anchor, syntax, file) = match &target {
            LinkTarget::Fragment(anchor) if own.is_none() => {
                sink.skip(
                    ctx.path().clone(),
                    Some(link.span),
                    format!(
                        "anchor `#{anchor}` cannot be checked: YADR documents define no anchors"
                    ),
                );
                continue;
            }
            LinkTarget::Fragment(anchor) => (anchor, own, None),
            LinkTarget::Local {
                path,
                anchor: Some(anchor),
                ..
            } if is_markdown(path) => {
                if ctx.workspace.existence(path) == Existence::Missing {
                    continue;
                }
                match ctx.workspace.project_document(path) {
                    Some(doc) => (anchor, doc.parsed.markdown(), Some(path)),
                    None => {
                        sink.skip(
                            ctx.path().clone(),
                            Some(link.span),
                            format!(
                                "content of `{path}` is not available to check anchor `#{anchor}`"
                            ),
                        );
                        continue;
                    }
                }
            }
            _ => continue,
        };
        let Some(syntax) = syntax else { continue };
        sink.performed();
        if anchor.is_empty() || anchor == "top" || syntax.anchors().any(|a| a == anchor) {
            continue;
        }
        let location = file.map_or_else(|| "this document".to_owned(), |p| format!("`{p}`"));
        let mut finding = ctx.finding(
            link.span,
            format!("anchor `#{anchor}` does not exist in {location}"),
        );
        if let Some(suggestion) = suggest(syntax, anchor) {
            finding = finding.help(format!("did you mean `#{suggestion}`?"));
        } else {
            finding = finding.help("anchors are derived from headings: lowercase, punctuation removed, spaces replaced by `-`");
        }
        sink.report(finding);
    }
}

fn suggest<'a>(syntax: &'a MarkdownSyntax, anchor: &str) -> Option<&'a str> {
    let wanted = crate::formats::madr::slug::slugify(anchor);
    syntax
        .anchors()
        .map(|a| {
            let distance = if a == wanted {
                0
            } else {
                crate::config::edit_distance_for_suggestions(a, &wanted)
            };
            (distance, a)
        })
        .filter(|(d, a)| *d <= 2.max(a.len() / 5))
        .min()
        .map(|(_, a)| a)
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::diagnostics::Diagnostic;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, positions, run, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn same_document_anchors() {
        let text = "# Title\n\n## Considered Options\n\n## Über Größe\n\n## Option\n\n## Option\n\n<a name=\"custom\"></a>\n\n[a](#considered-options) [b](#über-größe) [c](#option-1) [d](#custom) [e](#) [f](#%C3%BCber-gr%C3%B6%C3%9Fe)\n";
        assert!(run("MG302", text).is_empty());
    }

    #[test]
    fn broken_same_document_anchor_with_suggestion() {
        let d = run(
            "MG302",
            "## Considered Options\n\n[x](#considered-option) [y](#Considered-Options)\n",
        );
        assert_eq!(positions(&d), vec![(3, 1), (3, 25)]);
        assert_eq!(
            d[0].help.as_deref(),
            Some("did you mean `#considered-options`?")
        );
        assert_eq!(
            d[1].help.as_deref(),
            Some("did you mean `#considered-options`?")
        );
    }

    #[test]
    fn duplicate_suffix_beyond_count() {
        assert_eq!(run("MG302", "## A\n\n## A\n\n[x](#a-2)\n").len(), 1);
    }

    fn cross(target_text: Option<&str>) -> (Vec<Diagnostic>, crate::diagnostics::Report) {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("docs/adr/0001-x.md"),
            "[a](0002-y.md#decision-outcome) [b](0002-y.md#nope)\n",
        ));
        if let Some(text) = target_text {
            ws.add_supporting_document(SourceDocument::new(path("docs/adr/0002-y.md"), text));
        }
        let d = run_workspace(
            "MG302",
            &ws,
            Config::default(),
            &ResourceResults::disabled(),
        );
        let mut config = Config::default();
        config.lint.select = vec!["MG302".into()];
        let report = crate::engine::Linter::new(config)
            .expect("config")
            .check_workspace(&ws, &ResourceResults::disabled());
        (d, report)
    }

    #[test]
    fn cross_document_anchors() {
        let (d, _) = cross(Some("# Y\n\n## Decision Outcome\n"));
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("docs/adr/0002-y.md"));
    }

    #[test]
    fn cross_document_without_content_is_skipped() {
        let (d, report) = cross(None);
        assert!(d.is_empty());
        assert_eq!(report.skipped.len(), 2);
    }

    #[test]
    fn requirements_ask_for_target_document() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("a/0001-x.md"),
            "[a](../b/y.md#z) [c](img.png#x)\n",
        ));
        let linter = crate::engine::Linter::new(Config::default()).expect("config");
        let req = linter.requirements(&ws);
        assert_eq!(
            req.documents.into_iter().collect::<Vec<_>>(),
            vec![path("b/y.md")]
        );
    }

    #[test]
    fn yadr_links_to_markdown_anchors() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("docs/adr/0001-x.yaml"),
            "more-information: '[a](0002-y.md#decision-outcome) [b](0002-y.md#nope) [c](#local)'\n",
        ));
        ws.add_supporting_document(SourceDocument::new(
            path("docs/adr/0002-y.md"),
            "# Y\n\n## Decision Outcome\n",
        ));
        let mut config = crate::rules::testing::yadr_config();
        config.lint.select = vec!["MG302".into()];
        let report = crate::engine::Linter::new(config)
            .expect("config")
            .check_workspace(&ws, &ResourceResults::disabled());
        assert_eq!(report.diagnostics.len(), 1);
        assert!(report.diagnostics[0].message.contains("`#nope`"));
        assert_eq!(report.skipped.len(), 1);
        assert!(
            report.skipped[0]
                .reason
                .contains("YADR documents define no anchors")
        );
    }
}
