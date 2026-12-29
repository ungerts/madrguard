use super::{check_paths, classified, need_paths, noun, skip_unresolved, unresolved};
use crate::diagnostics::Severity;
use crate::links::LinkTarget;
use crate::resources::Requirements;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG301",
        name: "missing-local-target",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "Relative links and images must point to existing files",
        description: "Reports links and images whose relative path (resolved against the ADR's directory, after percent-decoding) does not exist in the project, and paths that leave the project root via `..`. Matching is case-sensitive on every platform, so a link that only works on a case-insensitive file system is reported. Targets whose existence is unknown are reported as skipped, not as violations. In YADR documents, Markdown links in string values are checked; a link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "Broken links leave readers without the referenced information.",
        valid_example: "![Overview](images/overview.png)",
        invalid_example: "![Overview](images/overveiw.png)",
        madrlint: &["MADR12a"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Document(needs),
};

fn needs(ctx: &DocumentContext<'_>, requirements: &mut Requirements) {
    need_paths(ctx, requirements, false);
}

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    check_paths(ctx, sink, false);
    for (link, _) in unresolved(ctx) {
        skip_unresolved(ctx, sink, link);
    }
    for (link, target) in classified(ctx) {
        if let LinkTarget::OutsideProject(path) = target {
            sink.report(
                ctx.finding(
                    link.span,
                    format!(
                        "{} target `{path}` lies outside the project root",
                        noun(link)
                    ),
                )
                .help("link only to files inside the project, or use a URL"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::diagnostics::Diagnostic;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, positions, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    fn ws(text: &str, files: &[&str]) -> Workspace {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path("docs/adr/0001-x.md"), text));
        for f in files {
            ws.add_file(path(f));
        }
        ws.mark_listed(path("docs/adr"));
        ws.mark_listed(path("docs/adr/images"));
        ws
    }

    fn check(ws: &Workspace) -> Vec<Diagnostic> {
        run_workspace("MG301", ws, Config::default(), &ResourceResults::disabled())
    }

    #[test]
    fn existing_targets() {
        let text = "[a](0002-y.md) ![b](images/a%20b.png) [c](images/a b.png) [d](images/) [e](./0002-y.md#x)\n";
        let w = ws(text, &["docs/adr/0002-y.md", "docs/adr/images/a b.png"]);
        assert!(check(&w).is_empty());
    }

    #[test]
    fn missing_link_and_image_with_suggestion() {
        let w = ws(
            "x [a](0003-z.md)\n\n![o](images/overveiw.png)\n",
            &["docs/adr/images/overview.png"],
        );
        let d = check(&w);
        assert_eq!(positions(&d), vec![(1, 3), (3, 1)]);
        assert_eq!(d[1].help.as_deref(), Some("did you mean `overview.png`?"));
    }

    #[test]
    fn case_mismatch_is_reported_everywhere() {
        let w = ws("[a](0002-Y.md)\n", &["docs/adr/0002-y.md"]);
        let d = check(&w);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].help.as_deref(), Some("did you mean `0002-y.md`?"));
    }

    #[test]
    fn outside_project() {
        let w = ws("[a](../../../x.md)\n", &[]);
        assert_eq!(check(&w).len(), 1);
    }

    #[test]
    fn unknown_existence_is_skipped_not_reported() {
        let mut w = Workspace::new();
        w.add_target(SourceDocument::new(
            path("docs/adr/0001-x.md"),
            "[a](../other/x.md)\n",
        ));
        let linter = crate::engine::Linter::new(Config::default()).expect("config");
        let report = linter.check_workspace(&w, &ResourceResults::disabled());
        assert!(report.diagnostics.iter().all(|d| d.rule_id != "MG301"));
        assert!(report.skipped.iter().any(|s| s.rule_id == "MG301"));
        let req = linter.requirements(&w);
        assert!(req.paths.contains(&path("docs/other/x.md")));
    }

    #[test]
    fn links_in_code_are_ignored() {
        let w = ws("`[a](nope.md)`\n\n```\n[b](nope.md)\n```\n", &[]);
        assert!(check(&w).is_empty());
    }

    #[test]
    fn yadr_string_values() {
        use crate::rules::testing::yadr_config;
        let mut w = Workspace::new();
        let text = "title: T\nmore-information: |\n  See [ADR 2](0002-y.md) and\n  [ADR 3](0003-z.yaml).\ncontext-and-problem-statement: '![o](images/overveiw.png)'\n";
        w.add_target(SourceDocument::new(path("docs/adr/0001-x.yaml"), text));
        w.add_file(path("docs/adr/0002-y.md"));
        w.add_file(path("docs/adr/images/overview.png"));
        w.mark_listed(path("docs/adr"));
        w.mark_listed(path("docs/adr/images"));
        let d = run_workspace("MG301", &w, yadr_config(), &ResourceResults::disabled());
        assert_eq!(positions(&d), vec![(4, 3), (5, 33)]);
        assert!(d[0].message.contains("`0003-z.yaml`"));
        assert_eq!(d[1].help.as_deref(), Some("did you mean `overview.png`?"));
    }
}
