//! MG5xx: organization of ADR directories.
//!
//! An *ADR directory* is a directory that contains at least one lint target
//! in an enabled format (`files.formats`). *ADR files* are files with an
//! extension of an enabled format (Markdown, and YAML when YADR is enabled).
//! Rules about numbering and unexpected files need the complete directory
//! listing (the workspace *inventory*), which is independent of which files
//! were selected for document linting: files excluded from linting, and
//! files that are not ADR files at all, are still part of the inventory.
//! Only `organization.ignore` removes files from these rules.

pub(crate) mod duplicate_number;
pub(crate) mod invalid_filename;
pub(crate) mod numbering_gap;
pub(crate) mod numbering_start;
pub(crate) mod unexpected_file;

use std::collections::BTreeMap;

use crate::config::{FileMatcher, FilesConfig};
use crate::model::AdrId;
use crate::resources::Requirements;
use crate::rules::WorkspaceContext;
use crate::source::RelPath;
use crate::workspace::EntryKind;

/// Files of one ADR directory relevant for organization rules.
pub(super) struct AdrDirectory {
    /// The directory.
    pub path: RelPath,
    /// Whether `files` is the complete listing (otherwise: lint targets only).
    pub complete: bool,
    /// Non-ignored files, sorted.
    pub files: Vec<RelPath>,
    /// File selection settings, for the enabled formats.
    files_config: FilesConfig,
}

impl AdrDirectory {
    /// Whether `path` is an ADR file (an enabled format's extension).
    pub fn is_adr_file(&self, path: &RelPath) -> bool {
        self.files_config.is_adr_path(path)
    }

    /// ADR files.
    pub fn adr_files(&self) -> impl Iterator<Item = &RelPath> {
        self.files.iter().filter(|p| self.is_adr_file(p))
    }

    /// ADR files with a number prefix, sorted by number then path.
    pub fn numbered(&self) -> Vec<(AdrId, &RelPath)> {
        let mut numbered: Vec<_> = self
            .adr_files()
            .filter_map(|p| Some((AdrId::from_file_name(p.file_name()?)?, p)))
            .collect();
        numbered.sort_by(|a, b| (a.0.number, a.1).cmp(&(b.0.number, b.1)));
        numbered
    }
}

fn ignore_matcher(ctx: &WorkspaceContext<'_>) -> Option<FileMatcher> {
    FileMatcher::new(&ctx.config.organization.ignore, "organization.ignore").ok()
}

/// Parent directories of lint targets in enabled formats.
fn directory_paths(ctx: &WorkspaceContext<'_>) -> Vec<RelPath> {
    let mut dirs: Vec<RelPath> = ctx
        .workspace
        .targets()
        .filter(|p| {
            matches!(ctx.workspace.format(p), Some(Ok(format)) if ctx.config.files.enables(*format))
        })
        .filter_map(RelPath::parent)
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// All ADR directories with their relevant files.
pub(super) fn adr_directories(ctx: &WorkspaceContext<'_>) -> Vec<AdrDirectory> {
    let ignore = ignore_matcher(ctx);
    let ignored = |p: &RelPath| ignore.as_ref().is_some_and(|m| m.matches(p));
    directory_paths(ctx)
        .into_iter()
        .map(|dir| {
            let (complete, files): (bool, Vec<RelPath>) = match ctx.workspace.children(&dir) {
                Some(children) => (
                    true,
                    children
                        .into_iter()
                        .filter(|(_, kind)| *kind == EntryKind::File)
                        .map(|(p, _)| p)
                        .collect(),
                ),
                None => {
                    let mut by_name = BTreeMap::new();
                    for target in ctx.workspace.targets() {
                        if target.parent().as_ref() == Some(&dir) {
                            by_name.insert(target.clone(), ());
                        }
                    }
                    (false, by_name.into_keys().collect())
                }
            };
            AdrDirectory {
                path: dir,
                complete,
                files: files.into_iter().filter(|p| !ignored(p)).collect(),
                files_config: ctx.config.files.clone(),
            }
        })
        .collect()
}

/// Requests complete listings of all ADR directories.
pub(super) fn need_listings(ctx: &WorkspaceContext<'_>, requirements: &mut Requirements) {
    for dir in directory_paths(ctx) {
        if !ctx.workspace.is_listed(&dir) {
            requirements.directories.insert(dir);
        }
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use crate::config::Config;
    use crate::diagnostics::Diagnostic;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    /// A listed directory `adr` with the given files; Markdown and YAML
    /// files are targets.
    pub fn listed(files: &[&str]) -> Workspace {
        let mut ws = Workspace::new();
        for f in files {
            let p = path(&format!("adr/{f}"));
            if f.ends_with(".md") {
                ws.add_target(SourceDocument::new(p, "# T\n"));
            } else if f.ends_with(".yaml") {
                ws.add_target(SourceDocument::new(p, "title: T\n"));
            } else {
                ws.add_file(p);
            }
        }
        ws.mark_listed(path("adr"));
        ws
    }

    pub(crate) use crate::rules::testing::yadr_config;

    pub fn run(rule: &str, ws: &Workspace, config: Config) -> Vec<Diagnostic> {
        run_workspace(rule, ws, config, &ResourceResults::disabled())
    }

    pub fn paths(diagnostics: &[Diagnostic]) -> Vec<String> {
        diagnostics
            .iter()
            .map(|d| d.location.path.as_str().to_owned())
            .collect()
    }
}
