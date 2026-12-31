//! File discovery and workspace construction from the file system.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use madrguard_core::config::FileMatcher;
use madrguard_core::diagnostics::OperationalFailure;
use madrguard_core::workspace::{EntryKind, Existence};
use madrguard_core::{Config, ConfigError, RelPath, Requirements, SourceDocument, Workspace};

use crate::FsError;
use crate::display::{config_error, on_one_line, show};
use crate::project::{missing_path, no_rel_path, to_abs, to_rel};

/// What to analyze.
#[derive(Debug, Default)]
pub struct Inputs {
    /// Lint targets, on disk or in `buffers`.
    pub files: BTreeMap<RelPath, PathBuf>,
    /// Texts held in memory, such as standard input or the unsaved contents
    /// of an editor. They take precedence over the files on disk, both as
    /// lint targets (when listed in `files`) and as link targets.
    pub buffers: BTreeMap<RelPath, Arc<str>>,
    /// Lint targets that are only texts, without a known path in the project,
    /// by label ([`SourceDocument::without_path`]).
    pub unlocated: BTreeMap<RelPath, Arc<str>>,
    /// Directory arguments; ADR directories below them are listed completely
    /// for organization rules.
    pub directories: Vec<RelPath>,
}

/// Collects lint targets from the path arguments.
///
/// Directories are walked recursively, honoring `.gitignore` and skipping
/// hidden files; files of an enabled format (`files.formats`: Markdown, and
/// YAML when YADR is enabled) matching `files.include` and not matching
/// `files.exclude` are selected. Explicitly named files are always selected.
///
/// # Errors
///
/// Returns [`FsError::Path`] for missing paths, paths outside the root and paths
/// whose part below the root is not valid UTF-8.
pub fn discover(root: &Path, paths: &[PathBuf], config: &Config) -> Result<Inputs, FsError> {
    let invalid = |e: ConfigError| FsError::Config {
        path: None,
        message: e.to_string(),
        shown: config_error(&e),
    };
    let include = FileMatcher::new(&config.files.include, "files.include").map_err(invalid)?;
    let exclude = FileMatcher::new(&config.files.exclude, "files.exclude").map_err(invalid)?;
    let mut inputs = Inputs::default();
    for path in paths {
        let rel = to_rel(root, path).ok_or_else(|| no_rel_path(path, root))?;
        if path.is_file() {
            inputs.files.insert(rel, path.clone());
        } else if path.is_dir() {
            inputs.directories.push(rel);
            let walker = ignore::WalkBuilder::new(path)
                .hidden(true)
                .git_ignore(true)
                .require_git(false)
                .sort_by_file_name(|a, b| a.cmp(b))
                .build();
            for entry in walker {
                let entry = entry.map_err(|e| {
                    // The error names the path below `path` that causes it.
                    let error = on_one_line(&e.to_string());
                    FsError::Io(format!("cannot walk `{}`: {error}", show(path)))
                })?;
                if !entry.file_type().is_some_and(|t| t.is_file()) {
                    continue;
                }
                let Some(rel) = to_rel(root, entry.path()) else {
                    continue;
                };
                if config.files.is_adr_path(&rel)
                    && (include.is_empty() || include.matches(&rel))
                    && !exclude.matches(&rel)
                {
                    inputs.files.insert(rel, entry.path().to_path_buf());
                }
            }
        } else {
            return Err(missing_path(path));
        }
    }
    Ok(inputs)
}

/// Builds the initial workspace from the inputs. Files that cannot be read
/// as UTF-8 become operational failures.
pub fn build_workspace(inputs: &Inputs) -> (Workspace, Vec<OperationalFailure>) {
    let mut workspace = Workspace::new();
    let mut failures = Vec::new();
    for (rel, path) in &inputs.files {
        let text = match inputs.buffers.get(rel) {
            Some(text) => Ok(Arc::clone(text)),
            None => read_text(path),
        };
        match text {
            Ok(text) => workspace.add_target(SourceDocument::new(rel.clone(), text)),
            Err(message) => {
                workspace.add_file(rel.clone());
                failures.push(OperationalFailure {
                    path: Some(rel.clone()),
                    message,
                });
            }
        }
    }
    for (label, text) in &inputs.unlocated {
        workspace.add_target(SourceDocument::without_path(
            label.clone(),
            Arc::clone(text),
        ));
    }
    (workspace, failures)
}

fn read_text(path: &Path) -> Result<Arc<str>, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    String::from_utf8(bytes)
        .map(Arc::from)
        .map_err(|_| "file is not valid UTF-8".to_owned())
}

/// Case-sensitive file system lookups with cached directory listings.
#[derive(Debug)]
pub struct FsCache {
    root: PathBuf,
    listings: HashMap<RelPath, Option<Vec<(String, EntryKind)>>>,
}

impl FsCache {
    /// A cache rooted at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            listings: HashMap::new(),
        }
    }

    /// Entries of a directory, sorted; `None` if it is not a readable directory.
    pub fn list(&mut self, dir: &RelPath) -> Option<&[(String, EntryKind)]> {
        let root = &self.root;
        self.listings
            .entry(dir.clone())
            .or_insert_with(|| {
                let mut entries: Vec<_> = fs::read_dir(to_abs(root, dir))
                    .ok()?
                    .filter_map(Result::ok)
                    .filter_map(|e| {
                        let name = e.file_name().into_string().ok()?;
                        let kind = if fs::metadata(e.path()).ok()?.is_dir() {
                            EntryKind::Directory
                        } else {
                            EntryKind::File
                        };
                        Some((name, kind))
                    })
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                Some(entries)
            })
            .as_deref()
    }

    /// Whether `path` exists with exactly this spelling (letter case
    /// included), independent of the platform's file system semantics.
    pub fn exists_exact(&mut self, path: &RelPath) -> Option<EntryKind> {
        // From the root down to the first part that is missing or no directory.
        // A loop, because a path from a document can have any depth.
        let mut directory = RelPath::root();
        let mut segments = path.segments().peekable();
        while let Some(name) = segments.next() {
            let (_, kind) = self.list(&directory)?.iter().find(|(n, _)| n == name)?;
            if segments.peek().is_none() {
                return Some(*kind);
            }
            if *kind != EntryKind::Directory {
                return None;
            }
            directory = directory.join(name).ok()?;
        }
        Some(EntryKind::Directory)
    }
}

/// Satisfies the engine's requirements from the file system.
///
/// Directory listings are only provided for directories below a directory
/// argument. For the parent directory of a single checked file, the listing
/// stays unknown, and the organization rules that need it are reported as
/// skipped.
pub fn satisfy(
    workspace: &mut Workspace,
    requirements: &Requirements,
    inputs: &Inputs,
    fs_cache: &mut FsCache,
) {
    for dir in &requirements.directories {
        if !inputs.directories.iter().any(|d| dir.starts_with(d)) {
            continue;
        }
        let Some(entries) = fs_cache.list(dir).map(<[_]>::to_vec) else {
            continue;
        };
        for (name, kind) in entries {
            let Ok(child) = dir.join(&name) else { continue };
            match kind {
                EntryKind::File => workspace.add_file(child),
                EntryKind::Directory => workspace.add_directory(child),
            }
        }
        workspace.mark_listed(dir.clone());
    }
    for path in requirements.paths.iter().chain(&requirements.documents) {
        if workspace.existence(path) != Existence::Unknown && !requirements.documents.contains(path)
        {
            continue;
        }
        if let Some(text) = inputs.buffers.get(path) {
            if !workspace.has_document(path) {
                workspace
                    .add_supporting_document(SourceDocument::new(path.clone(), Arc::clone(text)));
            }
            continue;
        }
        match fs_cache.exists_exact(path) {
            Some(EntryKind::File) => {
                if requirements.documents.contains(path) && !workspace.has_document(path) {
                    match read_text(&to_abs(&fs_cache.root, path)) {
                        Ok(text) => workspace
                            .add_supporting_document(SourceDocument::new(path.clone(), text)),
                        Err(_) => workspace.add_file(path.clone()),
                    }
                } else {
                    workspace.add_file(path.clone());
                }
            }
            Some(EntryKind::Directory) => workspace.add_directory(path.clone()),
            None => workspace.add_missing(path.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_existence_of_a_very_deep_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("a/a")).expect("directories");
        fs::write(dir.path().join("b"), "").expect("write");
        let mut cache = FsCache::new(dir.path());
        for first in ["a", "b", "c"] {
            let path = format!("{first}/{}", "a/".repeat(200_000));
            let path = RelPath::new(&path).expect("path");
            assert_eq!(cache.exists_exact(&path), None);
        }
        let known: Vec<_> = cache.listings.keys().map(RelPath::as_str).collect();
        assert_eq!(known.len(), 3, "only the root, `a` and `a/a`: {known:?}");
    }

    #[test]
    fn buffers_take_precedence_over_the_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = |s: &str| RelPath::new(s).expect("path");
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::write(&path, text).expect("write");
            path
        };
        let mut inputs = Inputs::default();
        inputs.files.insert(p("a.md"), write("a.md", "disk"));
        inputs.files.insert(p("b.md"), write("b.md", "disk"));
        write("c.md", "disk");
        for name in ["a.md", "c.md", "unsaved.md"] {
            inputs.buffers.insert(p(name), "buffer".into());
        }

        let (mut workspace, failures) = build_workspace(&inputs);
        assert!(failures.is_empty());
        let requirements = Requirements {
            documents: [p("c.md"), p("unsaved.md")].into(),
            ..Requirements::default()
        };
        let mut cache = FsCache::new(dir.path());
        satisfy(&mut workspace, &requirements, &inputs, &mut cache);

        let text = |name: &str| workspace.source(&p(name)).map(SourceDocument::text);
        assert_eq!(text("a.md"), Some("buffer"));
        assert_eq!(text("b.md"), Some("disk"));
        assert_eq!(text("c.md"), Some("buffer"));
        assert_eq!(text("unsaved.md"), Some("buffer"));
        assert!(!workspace.is_target(&p("c.md")));
    }

    #[test]
    fn exact_case_lookup() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("docs/img")).expect("mkdir");
        fs::write(dir.path().join("docs/img/Logo.png"), b"x").expect("write");
        let mut cache = FsCache::new(dir.path());
        let p = |s: &str| RelPath::new(s).expect("path");
        assert_eq!(
            cache.exists_exact(&p("docs/img/Logo.png")),
            Some(EntryKind::File)
        );
        assert_eq!(cache.exists_exact(&p("docs/img/logo.png")), None);
        assert_eq!(cache.exists_exact(&p("docs/IMG/Logo.png")), None);
        assert_eq!(
            cache.exists_exact(&p("docs/img")),
            Some(EntryKind::Directory)
        );
    }
}
