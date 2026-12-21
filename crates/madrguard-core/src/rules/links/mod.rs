//! MG3xx: links and referenced resources.

pub(crate) mod broken_external_link;
pub(crate) mod invalid_anchor;
pub(crate) mod missing_local_target;
pub(crate) mod missing_root_relative_target;
pub(crate) mod nonportable_path;

use crate::formats::madr::{Link, LinkKind};
use crate::links::{LinkTarget, classify};
use crate::resources::Requirements;
use crate::rules::{DocumentContext, Sink};
use crate::source::RelPath;
use crate::workspace::{EntryKind, Existence};

/// All links of a Markdown document with their classified targets.
pub(super) fn classified<'a>(ctx: &DocumentContext<'a>) -> Vec<(&'a Link, LinkTarget)> {
    ctx.markdown()
        .map(|md| {
            md.links
                .iter()
                .map(|link| (link, classify(&link.destination, ctx.path())))
                .collect()
        })
        .unwrap_or_default()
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
            Existence::Exists(_) => {}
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
    if let Some(suggestion) = similar_sibling(ctx, path) {
        finding = finding.help(format!("did you mean `{suggestion}`?"));
    } else if root_relative && looks_like_absolute_system_path(path) {
        finding = finding.help("paths starting with `/` are resolved against the project root on every platform; absolute file system paths only work on one machine");
    } else {
        finding = finding.help("correct the path or add the missing file");
    }
    finding
}

/// A sibling of `path` that differs only in letter case, or by a small
/// typo, when the parent directory is fully known.
fn similar_sibling(ctx: &DocumentContext<'_>, path: &RelPath) -> Option<String> {
    let name = path.file_name()?;
    let siblings = ctx.workspace.children(&path.parent()?)?;
    siblings
        .iter()
        .filter(|(_, kind)| *kind == EntryKind::File || *kind == EntryKind::Directory)
        .filter_map(|(p, _)| p.file_name().map(str::to_owned))
        .map(|candidate| {
            let distance = if candidate.eq_ignore_ascii_case(name) {
                0
            } else {
                crate::config::edit_distance_for_suggestions(&candidate, name)
            };
            (distance, candidate)
        })
        .filter(|(d, _)| *d <= 2)
        .min()
        .map(|(_, c)| c)
}

fn looks_like_absolute_system_path(path: &RelPath) -> bool {
    ["home", "Users", "tmp", "var", "etc", "opt", "usr", "mnt"]
        .iter()
        .any(|p| path.segments().next() == Some(*p))
}
