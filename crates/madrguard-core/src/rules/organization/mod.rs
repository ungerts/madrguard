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
//!
//! If the listing of an ADR directory is unknown, the rules that need it
//! record one skipped check per directory ([`listed_adr_directories`]). A
//! listing that is known but contains nothing relevant is not skipped.
//!
//! A target without a known path belongs to no ADR directory. Every rule
//! records one skipped check for it ([`adr_directories`]).

pub(crate) mod duplicate_number;
pub(crate) mod invalid_filename;
pub(crate) mod numbering_gap;
pub(crate) mod numbering_start;
pub(crate) mod unexpected_file;

use std::collections::BTreeMap;

use crate::config::{FileMatcher, FilesConfig};
use crate::model::AdrId;
use crate::resources::Requirements;
use crate::rules::{Sink, UNKNOWN_PATH, WorkspaceContext};
use crate::source::{RelPath, SourceDocument};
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

/// Lint targets in enabled formats.
fn adr_targets<'a>(ctx: &WorkspaceContext<'a>) -> impl Iterator<Item = &'a SourceDocument> {
    let WorkspaceContext {
        workspace, config, ..
    } = *ctx;
    workspace
        .targets()
        .filter(move |p| {
            matches!(workspace.format(p), Some(Ok(format)) if config.files.enables(*format))
        })
        .filter_map(|p| workspace.source(p))
}

/// Parent directories of lint targets in enabled formats.
fn directory_paths(ctx: &WorkspaceContext<'_>) -> Vec<RelPath> {
    let mut dirs: Vec<RelPath> = adr_targets(ctx)
        .filter_map(|d| d.known_path()?.parent())
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// All ADR directories with their relevant files. Each target that cannot be
/// assigned to one, because its path is unknown, is recorded as a skipped
/// check.
pub(super) fn adr_directories(ctx: &WorkspaceContext<'_>, sink: &mut Sink) -> Vec<AdrDirectory> {
    let directories = known_directories(ctx);
    for document in adr_targets(ctx).filter(|d| d.known_path().is_none()) {
        sink.skip(document.path().clone(), None, UNKNOWN_PATH);
    }
    directories
}

fn known_directories(ctx: &WorkspaceContext<'_>) -> Vec<AdrDirectory> {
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
                        let source = ctx.workspace.source(target);
                        if source.is_some_and(|s| s.known_path().is_some())
                            && target.parent().as_ref() == Some(&dir)
                        {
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

/// The ADR directories whose complete listing is known. Each of the others is
/// recorded as a skipped check: absent files are unknown, not missing.
pub(super) fn listed_adr_directories(
    ctx: &WorkspaceContext<'_>,
    sink: &mut Sink,
) -> Vec<AdrDirectory> {
    let (listed, unlisted): (Vec<_>, Vec<_>) = adr_directories(ctx, sink)
        .into_iter()
        .partition(|d| d.complete);
    for dir in unlisted {
        let reason = format!(
            "the complete listing of directory `{}` is unknown",
            dir.path
        );
        sink.skip(dir.path, None, reason);
    }
    if !listed.is_empty() {
        sink.performed();
    }
    listed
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
    use crate::engine::Linter;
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

    /// A workspace of Markdown targets without any directory listing.
    pub fn unlisted(files: &[&str]) -> Workspace {
        let mut ws = Workspace::new();
        for f in files {
            ws.add_target(SourceDocument::new(path(f), "# T\n"));
        }
        ws
    }

    /// The directory and reason of each check that `rule` skips.
    pub fn skips(rule: &str, ws: &Workspace, mut config: Config) -> Vec<(String, String)> {
        config.lint.select = vec![rule.to_owned()];
        let linter = Linter::new(config).expect("valid test configuration");
        let report = linter.check_workspace(ws, &ResourceResults::disabled());
        report
            .skipped
            .into_iter()
            .map(|s| {
                assert_eq!(s.rule_id, rule);
                (s.location.path.as_str().to_owned(), s.reason)
            })
            .collect()
    }

    #[test]
    fn targets_without_a_path_are_skipped() {
        let unnamed = |label: &str| SourceDocument::without_path(path(label), "# T\n");
        let skip = |label: &str| {
            (
                label.to_owned(),
                "the path of the document is unknown".to_owned(),
            )
        };
        for rule in ["MG501", "MG502", "MG503", "MG504", "MG505"] {
            let mut config = yadr_config();
            config.lint.select = vec![rule.to_owned()];
            let analyze = |ws: &Workspace| {
                Linter::new(config.clone())
                    .expect("config")
                    .analyze(ws, &ResourceResults::disabled())
            };
            // Whatever the label looks like, also next to a listed directory.
            let mut ws = Workspace::new();
            ws.add_target(unnamed("stdin.md"));
            ws.add_target(unnamed("adr/0001-x.yaml"));
            let expected = [skip("adr/0001-x.yaml"), skip("stdin.md")];
            assert!(run(rule, &ws, yadr_config()).is_empty());
            assert_eq!(skips(rule, &ws, yadr_config()), expected);
            assert!(analyze(&ws).all_skipped());
            let linter = Linter::new(config.clone()).expect("config");
            assert!(linter.requirements(&ws).directories.is_empty());

            // A target with a path is judged as usual.
            let mut ws = listed(&["0001-x.md"]);
            ws.add_target(unnamed("adr/0001-y.md"));
            assert!(run(rule, &ws, yadr_config()).is_empty());
            assert_eq!(skips(rule, &ws, yadr_config()), [skip("adr/0001-y.md")]);
            assert!(!analyze(&ws).all_skipped());

            // The format of the document is not enabled.
            let mut ws = Workspace::new();
            ws.add_target(unnamed("stdin.yaml"));
            assert_eq!(skips(rule, &ws, Config::default()), []);
        }

        // Switched off by the settings.
        let mut config = Config::default();
        config.organization.require_contiguous_numbers = false;
        let mut ws = Workspace::new();
        ws.add_target(unnamed("stdin.md"));
        assert_eq!(skips("MG504", &ws, config), []);
    }

    /// Checks how a rule that needs complete listings treats unknown, known
    /// and known but irrelevant ones.
    pub fn assert_skips_only_unknown_listings(rule: &str) {
        let reason = |dir: &str| format!("the complete listing of directory `{dir}` is unknown");

        // One skip per directory, not per document; the root is a directory.
        let ws = unlisted(&["0007-r.md", "a/0007-x.md", "a/0009-y.md", "b/0007-z.md"]);
        assert!(run(rule, &ws, Config::default()).is_empty());
        assert_eq!(
            skips(rule, &ws, Config::default()),
            [("", "."), ("a", "a"), ("b", "b")].map(|(path, dir)| (path.to_owned(), reason(dir)))
        );

        // Only the unknown listing is skipped if another one is known.
        let mut ws = unlisted(&["a/0001-x.md", "b/0001-z.md"]);
        ws.mark_listed(path("a"));
        assert_eq!(
            skips(rule, &ws, Config::default()),
            [("b".to_owned(), reason("b"))]
        );

        // Known listings, also without any numbered ADR.
        for files in [&["0001-a.md", "0003-b.md", "x.txt"][..], &["README.md"]] {
            assert_eq!(skips(rule, &listed(files), Config::default()), []);
        }

        // A known, empty listing: every file is ignored.
        let mut config = Config::default();
        config.organization.ignore = vec!["**".to_owned()];
        assert_eq!(skips(rule, &listed(&["0002-a.md"]), config), []);

        // Directories without targets in an enabled format are not ADR
        // directories, so the rule does not apply.
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path("a/0001-x.yaml"), "title: T\n"));
        assert_eq!(skips(rule, &ws, Config::default()), []);

        // An ignored rule does not run, so it skips nothing.
        let mut config = Config::default();
        config.lint.ignore = vec![rule.to_owned()];
        assert_eq!(skips(rule, &unlisted(&["a/0001-x.md"]), config), []);
    }

    pub fn paths(diagnostics: &[Diagnostic]) -> Vec<String> {
        diagnostics
            .iter()
            .map(|d| d.location.path.as_str().to_owned())
            .collect()
    }
}
