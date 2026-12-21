//! File discovery and workspace construction from the file system.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use madrguard_core::config::FileMatcher;
use madrguard_core::diagnostics::OperationalFailure;
use madrguard_core::workspace::{EntryKind, Existence};
use madrguard_core::{Config, RelPath, Requirements, SourceDocument, Workspace};

use crate::CliError;
use crate::project::{to_abs, to_rel};

/// What to analyze.
#[derive(Debug, Default)]
pub struct Inputs {
    /// Lint targets on disk.
    pub files: BTreeMap<RelPath, PathBuf>,
    /// A document read from stdin with its logical path.
    pub stdin: Option<(RelPath, String)>,
    /// Directory arguments; ADR directories below them are listed completely
    /// for organization rules.
    pub directories: Vec<RelPath>,
}

/// Collects lint targets from the path arguments.
///
/// Directories are walked recursively, honoring `.gitignore` and skipping
/// hidden files; Markdown files matching `files.include` and not matching
/// `files.exclude` are selected. Explicitly named files are always selected.
///
/// # Errors
///
/// Returns [`CliError::Usage`] for missing paths or paths outside the root.
pub fn discover(root: &Path, paths: &[PathBuf], config: &Config) -> Result<Inputs, CliError> {
    let include = FileMatcher::new(&config.files.include, "files.include")
        .map_err(|e| CliError::Config(e.to_string()))?;
    let exclude = FileMatcher::new(&config.files.exclude, "files.exclude")
        .map_err(|e| CliError::Config(e.to_string()))?;
    let mut inputs = Inputs::default();
    for path in paths {
        let rel = to_rel(root, path).ok_or_else(|| {
            CliError::Usage(format!(
                "`{}` is outside the project root `{}`; use --root to choose another root",
                path.display(),
                root.display()
            ))
        })?;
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
                let entry = entry
                    .map_err(|e| CliError::Io(format!("cannot walk `{}`: {e}", path.display())))?;
                if !entry.file_type().is_some_and(|t| t.is_file()) {
                    continue;
                }
                let Some(rel) = to_rel(root, entry.path()) else {
                    continue;
                };
                let markdown = rel.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown")
                });
                if markdown
                    && (include.is_empty() || include.matches(&rel))
                    && !exclude.matches(&rel)
                {
                    inputs.files.insert(rel, entry.path().to_path_buf());
                }
            }
        } else {
            return Err(CliError::Usage(format!(
                "`{}` does not exist",
                path.display()
            )));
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
        match read_text(path) {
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
    if let Some((rel, text)) = &inputs.stdin {
        workspace.add_target(SourceDocument::new(rel.clone(), text.as_str()));
    }
    (workspace, failures)
}

fn read_text(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "file is not valid UTF-8".to_owned())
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
        if path.is_root() {
            return Some(EntryKind::Directory);
        }
        let parent = path.parent()?;
        if !parent.is_root() && self.exists_exact(&parent) != Some(EntryKind::Directory) {
            return None;
        }
        let name = path.file_name()?.to_owned();
        self.list(&parent)?
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, kind)| *kind)
    }
}

/// Satisfies the engine's requirements from the file system.
///
/// Directory listings are only provided for directories below a directory
/// argument, so organization rules run for checked directories but not for
/// the parent directory of a single checked file.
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
