//! MG3xx: links and referenced resources.
//!
//! The links of an incomplete document are unknown, so every rule calls
//! [`Sink::skip_incomplete`] for it instead of finding none.

pub(crate) mod broken_external_link;
pub(crate) mod invalid_anchor;
pub(crate) mod missing_local_target;
pub(crate) mod missing_root_relative_target;
pub(crate) mod nonportable_path;

use crate::links::{Link, LinkKind, LinkTarget, UnresolvedTarget, classify_in};
use crate::resources::Requirements;
use crate::rules::{DocumentContext, Sink, UNKNOWN_PATH};
use crate::source::RelPath;
use crate::workspace::Existence;

/// All links of the document (Markdown links, or links in YADR string
/// values) with their classified targets, except for [`unresolved`] ones.
pub(super) fn classified<'a>(ctx: &DocumentContext<'a>) -> Vec<(&'a Link, LinkTarget)> {
    ctx.links()
        .iter()
        .filter_map(|link| Some((link, classify_in(&link.destination, ctx.source).ok()?)))
        .collect()
}

/// The relative links of a document whose path is unknown.
pub(super) fn unresolved<'a>(ctx: &DocumentContext<'a>) -> Vec<(&'a Link, UnresolvedTarget)> {
    ctx.links()
        .iter()
        .filter_map(|link| Some((link, classify_in(&link.destination, ctx.source).err()?)))
        .collect()
}

/// Records that a link from [`unresolved`] could not be checked.
pub(super) fn skip_unresolved(ctx: &DocumentContext<'_>, sink: &mut Sink, link: &Link) {
    sink.skip(
        ctx.path().clone(),
        Some(link.span),
        format!(
            "{UNKNOWN_PATH}, so the relative {} target `{}` cannot be resolved",
            noun(link),
            link.destination
        ),
    );
}

/// "link" or "image".
pub(super) fn noun(link: &Link) -> &'static str {
    match link.kind {
        LinkKind::Link => "link",
        LinkKind::Image => "image",
    }
}

/// Requests existence information for local targets of the given kind.
pub(super) fn need_paths(
    ctx: &DocumentContext<'_>,
    requirements: &mut Requirements,
    root_relative: bool,
) {
    for (_, target) in classified(ctx) {
        if let LinkTarget::Local {
            path,
            root_relative: r,
            ..
        } = target
            && r == root_relative
            && ctx.workspace.existence(&path) == Existence::Unknown
        {
            requirements.paths.insert(path);
        }
    }
}

/// Reports missing local targets of the given kind; unknown targets are
/// recorded as skipped checks.
pub(super) fn check_paths(ctx: &DocumentContext<'_>, sink: &mut Sink, root_relative: bool) {
    sink.not_applicable(); // Unless there is such a link.
    for (link, target) in classified(ctx) {
        let LinkTarget::Local {
            path,
            root_relative: r,
            ..
        } = target
        else {
            continue;
        };
        if r != root_relative {
            continue;
        }
        match ctx.workspace.existence(&path) {
            Existence::Exists(_) => sink.performed(),
            Existence::Missing => sink.report(missing(ctx, link, &path, root_relative)),
            Existence::Unknown => sink.skip(
                ctx.path().clone(),
                Some(link.span),
                format!("existence of `{path}` is unknown"),
            ),
        }
    }
}

fn missing(
    ctx: &DocumentContext<'_>,
    link: &Link,
    path: &RelPath,
    root_relative: bool,
) -> crate::rules::Finding {
    let what = noun(link);
    let mut finding = ctx.finding(
        link.span,
        if root_relative {
            format!(
                "{what} target `{}` does not exist (resolved against the project root as `{path}`)",
                link.destination
            )
        } else {
            format!(
                "{what} target `{}` does not exist (resolved as `{path}`)",
                link.destination
            )
        },
    );
    if let Some(suggestion) = ctx.suggestions.sibling(ctx.workspace, path) {
        finding = finding.help(format!("did you mean `{suggestion}`?"));
    } else if root_relative && looks_like_absolute_system_path(path) {
        finding = finding.help("paths starting with `/` are resolved against the project root on every platform; absolute file system paths only work on one machine");
    } else {
        finding = finding.help("correct the path or add the missing file");
    }
    finding
}

fn looks_like_absolute_system_path(path: &RelPath) -> bool {
    ["home", "Users", "tmp", "var", "etc", "opt", "usr", "mnt"]
        .iter()
        .any(|p| path.segments().next() == Some(*p))
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::diagnostics::{Diagnostic, Report};
    use crate::engine::Linter;
    use crate::resources::{Requirements, ResourceResults};
    use crate::rules::testing::{path, unreadable_yadr, yadr_config};
    use crate::rules::{Category, REGISTRY, Suggestions};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    fn linter(rules: &[&str]) -> Linter {
        let mut config: Config = yadr_config();
        config.lint.select = rules.iter().map(|r| (*r).to_owned()).collect();
        Linter::new(config).expect("config")
    }

    /// Everything the root contains is known, so a wrong resolution of a
    /// relative link against the label would be reported.
    fn workspace(label: &str, text: &str) -> Workspace {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::without_path(path(label), text));
        ws.add_supporting_document(SourceDocument::new(path("README.md"), "# Readme\n"));
        ws.mark_listed(path(""));
        ws
    }

    fn skipped(report: &Report) -> Vec<(&str, &str)> {
        report
            .skipped
            .iter()
            .map(|s| (s.rule_id.as_str(), s.reason.as_str()))
            .collect()
    }

    #[test]
    fn relative_links_need_the_path_of_the_document() {
        let links = "[a](x.md) ![b](../../b.png) [c](README.md#no) [d](x.txt#y)";
        for (label, text) in [
            ("stdin.md", links.to_owned()),
            ("stdin.yaml", format!("more-information: \"{links}\"\n")),
        ] {
            let ws = workspace(label, &text);
            let linter = linter(&["MG3"]);
            assert_eq!(linter.requirements(&ws), Requirements::default());
            let report = linter.check_workspace(&ws, &ResourceResults::disabled());
            assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
            let reason = |target: &str| {
                format!(
                    "the path of the document is unknown, so the relative {target} cannot be resolved"
                )
            };
            let mut actual = skipped(&report);
            actual.sort_unstable();
            assert_eq!(
                actual,
                [
                    ("MG301", reason("image target `../../b.png`").as_str()),
                    ("MG301", &reason("link target `README.md#no`")),
                    ("MG301", &reason("link target `x.md`")),
                    ("MG301", &reason("link target `x.txt#y`")),
                    ("MG302", &reason("link target `README.md#no`")),
                ]
            );
            assert!(report.skipped.iter().all(|s| s.location.start.is_some()));
        }
    }

    #[test]
    fn links_of_unreadable_documents_are_unknown() {
        let links = "[a](x.md) [b](/y.md#z) [c](#d) [e](C:\\f) <https://g.example/>";
        let texts = unreadable_yadr(links);
        // Also a link rule that is added later has to be among them.
        let rules: Vec<_> = REGISTRY
            .iter()
            .filter(|r| r.meta.category == Category::Links)
            .map(|r| {
                (
                    r.meta.id,
                    "the document could not be read; see the format's syntax rule",
                )
            })
            .collect();
        let linter = linter(&["MG3"]);
        for text in &texts {
            let label = path("adr/0001-x.yaml");
            for document in [
                SourceDocument::new(label.clone(), text.as_str()),
                SourceDocument::without_path(label.clone(), text.as_str()),
            ] {
                let mut ws = Workspace::new();
                ws.add_target(document);
                assert_eq!(linter.requirements(&ws), Requirements::default());
                for resources in [ResourceResults::disabled(), ResourceResults::enabled()] {
                    let analysis = linter.analyze(&ws, &resources);
                    let report = &analysis.report;
                    assert_eq!(report.diagnostics, [], "{text:.80}");
                    assert_eq!(skipped(report), rules, "{text:.80}");
                    assert!(report.skipped.iter().all(|s| s.location.path == label));
                    assert!(report.skipped.iter().all(|s| s.location.span.is_none()));
                    assert!(analysis.all_skipped());
                    // Enabling link checks would not help.
                    assert!(analysis.unvalidated.is_empty());
                }
            }
        }
    }

    #[test]
    fn findings_survive_a_used_up_effort() {
        let mut ws = Workspace::new();
        let text =
            "# Title\n\n[a](0002-z.md) [b](/adr/0002-x.md) [c](#titel) [d](0002-y.md#fila)\n";
        ws.add_target(SourceDocument::new(path("adr/0001-x.md"), text));
        ws.add_supporting_document(SourceDocument::new(path("adr/0002-y.md"), "# File\n"));
        ws.mark_listed(path("adr"));
        let linter = linter(&["MG3"]);
        let run = |effort| {
            let suggestions = Suggestions::with_effort(effort);
            let analysis = linter.analyze_with(&ws, &ResourceResults::disabled(), &suggestions);
            assert_eq!(skipped(&analysis.report), []);
            analysis.report.diagnostics
        };
        let suggested = |diagnostic: &Diagnostic| {
            let help = diagnostic.help.as_deref().expect("help");
            help.contains("did you mean")
        };
        let mut complete = run(1_000_000);
        let mut limited = run(0);
        assert_eq!(complete.len(), 4);
        assert!(complete.iter().all(suggested), "{complete:?}");
        assert!(!limited.iter().any(suggested), "{limited:?}");
        // Nothing else differs.
        for diagnostic in complete.iter_mut().chain(&mut limited) {
            diagnostic.help = None;
        }
        assert_eq!(complete, limited);
    }

    #[test]
    fn links_are_known_despite_unreadable_front_matter() {
        for front_matter in ["---\nstatus: [x\n---\n", "---\nstatus: x\n"] {
            let mut ws = Workspace::new();
            let text = format!("{front_matter}\n[a](/gone.md)\n");
            ws.add_target(SourceDocument::new(path("0001-x.md"), text));
            ws.mark_listed(path(""));
            let report = linter(&["MG3"]).check_workspace(&ws, &ResourceResults::disabled());
            assert_eq!(skipped(&report), []);
            assert_eq!(report.diagnostics.len(), 1, "{front_matter}");
            assert_eq!(report.diagnostics[0].rule_id, "MG303");
        }
    }

    #[test]
    fn other_links_do_not_need_the_path_of_the_document() {
        // The label equals the path of a project file with other headings.
        let text = "# Input\n\n[a](#input) [b](#file) [c](/stdin.md#file) [d](/stdin.md#input)\n\
                    [e](/gone.md) [f](/README.md#no) [g](/../x) [h](~/x)\n";
        let linter = linter(&["MG3"]);
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::without_path(path("stdin.md"), text));
        assert!(
            linter
                .requirements(&ws)
                .documents
                .contains(&path("stdin.md"))
        );
        let mut ws = workspace("stdin.md", text);
        ws.add_supporting_document(SourceDocument::new(path("stdin.md"), "# File\n"));
        let report = linter.check_workspace(&ws, &ResourceResults::disabled());
        assert_eq!(skipped(&report), []);
        let found: Vec<_> = report
            .diagnostics
            .iter()
            .map(|d| (d.rule_id.as_str(), d.message.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("MG302", "anchor `#file` does not exist in this document"),
                ("MG302", "anchor `#input` does not exist in `stdin.md`"),
                (
                    "MG303",
                    "link target `/gone.md` does not exist (resolved against the project root as `gone.md`)"
                ),
                ("MG302", "anchor `#no` does not exist in `README.md`"),
                ("MG301", "link target `/../x` lies outside the project root"),
                (
                    "MG304",
                    "link target `~/x` is a path relative to a home directory"
                ),
            ]
        );
    }
}
