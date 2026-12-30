//! Configuration discovery and project root resolution, for one path or for
//! all paths of a run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use madrguard_core::{Config, RelPath};

use crate::FsError;

/// Name of the configuration file.
pub const CONFIG_FILE: &str = "madrguard.toml";

/// The resolved project: root directory and repository configuration.
#[derive(Debug)]
pub struct Project {
    /// Absolute, lexically normalized project root.
    pub root: PathBuf,
    /// Repository configuration (defaults if no file was found).
    pub config: Config,
    /// The configuration file used, if any.
    pub config_path: Option<PathBuf>,
}

/// Makes `path` absolute (relative to `cwd`) and removes `.`/`..` lexically.
#[must_use]
pub fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Converts an absolute path below `root` into a project-relative path.
#[must_use]
pub fn to_rel(root: &Path, path: &Path) -> Option<RelPath> {
    let lexical = to_rel_lexical(root, path);
    let resolved = canonicalize_existing(root)
        .zip(canonicalize_existing(path))
        .map(|(root, path)| to_rel_lexical(&root, &path));
    match (lexical, resolved) {
        // A link inside `root` that leads outside it must be rejected.
        (Some(_), Some(None)) => None,
        (Some(rel), _) => Some(rel),
        (None, Some(rel)) => rel,
        (None, None) => None,
    }
}

fn to_rel_lexical(root: &Path, path: &Path) -> Option<RelPath> {
    let mut rest = path.components();
    for root_component in root.components() {
        let component = rest.next()?;
        if !same_component(root_component, component) {
            return None;
        }
    }
    let mut segments = Vec::new();
    for component in rest {
        match component {
            Component::Normal(s) => segments.push(s.to_str()?.to_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    RelPath::new(&segments.join("/")).ok()
}

/// Resolves symbolic links in the longest existing prefix of `path`,
/// keeping any non-existent trailing components unchanged.
fn canonicalize_existing(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut existing = path;
    let mut tail = Vec::new();
    loop {
        if let Ok(resolved) = existing.canonicalize() {
            let mut out = resolved;
            for component in tail.into_iter().rev() {
                out.push(component);
            }
            return Some(out);
        }
        // A broken symbolic link must not be treated as a plain missing entry
        // below its parent directory.
        if existing.is_symlink() {
            return None;
        }
        let name = existing.file_name()?;
        tail.push(name);
        existing = existing.parent()?;
    }
}

/// Compares path components; Windows file systems are case-insensitive, so
/// the root prefix is compared ignoring ASCII case there.
fn same_component(a: Component<'_>, b: Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    } else {
        a == b
    }
}

/// Converts a project-relative path into an absolute file system path.
#[must_use]
pub fn to_abs(root: &Path, path: &RelPath) -> PathBuf {
    let mut out = root.to_path_buf();
    for segment in path.segments() {
        out.push(segment);
    }
    out
}

/// Finds the configuration file in `start` or one of its ancestors, without
/// leaving the Git repository that contains `start`: the search stops at the
/// first directory that has a `.git` entry (a directory, or a file for
/// worktrees and submodules). A nested repository is a project of its own and
/// must not pick up the configuration of an enclosing project.
fn find_config(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        let candidate = dir.join(CONFIG_FILE);
        if candidate.is_file() {
            return Some(candidate);
        }
        if dir.join(".git").exists() {
            return None;
        }
    }
    None
}

/// Finds `name` in `start` or one of its ancestors.
fn find_upwards(start: &Path, name: &str) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.exists())
}

/// The path of `root` within the Git repository that contains it, or the
/// empty root path if there is no repository (or its path is not UTF-8).
#[must_use]
pub fn dir_in_repository(root: &Path) -> RelPath {
    find_upwards(root, ".git")
        .and_then(|git| to_rel(git.parent()?, root))
        .unwrap_or_else(RelPath::root)
}

fn config_error(path: &Path, message: String) -> FsError {
    FsError::Config {
        path: Some(path.to_path_buf()),
        message,
    }
}

/// Where the project of a path lies, before its configuration is read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Location {
    root: PathBuf,
    config_path: Option<PathBuf>,
}

impl Location {
    /// Resolves configuration file and root for a path in `start_dir`.
    fn find(cwd: &Path, start_dir: &Path, config: Option<&Path>, root: Option<&Path>) -> Self {
        let config_path = match config {
            Some(path) => Some(absolute(cwd, path)),
            None => find_config(start_dir),
        };
        let root = match root {
            Some(root) => absolute(cwd, root),
            None => config_path
                .as_ref()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(|| {
                    find_upwards(start_dir, ".git").and_then(|g| g.parent().map(Path::to_path_buf))
                })
                .unwrap_or_else(|| cwd.to_path_buf()),
        };
        Self { root, config_path }
    }

    /// The same for every spelling of the same root and configuration file:
    /// letter case, prefixes and symbolic links are resolved.
    fn identity(&self) -> Self {
        // A file that is missing or cannot be resolved is only equal to itself.
        let resolve = |path: &PathBuf| path.canonicalize().unwrap_or_else(|_| path.clone());
        Self {
            root: resolve(&self.root),
            config_path: self.config_path.as_ref().map(resolve),
        }
    }

    /// Reads the configuration.
    fn load(self, explicit_root: bool) -> Result<Project, FsError> {
        let config = match &self.config_path {
            Some(path) => {
                if !path.is_file() {
                    return Err(FsError::Path(format!(
                        "configuration file `{}` does not exist",
                        path.display()
                    )));
                }
                let text = fs::read_to_string(path).map_err(|e| {
                    config_error(path, format!("cannot read `{}`: {e}", path.display()))
                })?;
                Config::from_toml_str(&text)
                    .map_err(|e| config_error(path, format!("{}: {e}", path.display())))?
            }
            None => Config::default(),
        };
        if explicit_root {
            require_directory(&self.root)?;
        }
        Ok(Project {
            root: self.root,
            config,
            config_path: self.config_path,
        })
    }
}

fn require_directory(root: &Path) -> Result<(), FsError> {
    if root.is_dir() {
        return Ok(());
    }
    Err(FsError::Path(format!(
        "project root `{}` is not a directory",
        root.display()
    )))
}

/// The error for a `path` that does not lie below `root`.
#[must_use]
pub fn outside_root(path: &Path, root: &Path) -> FsError {
    FsError::Path(format!(
        "`{}` is outside the project root `{}`; use --root to choose another root",
        path.display(),
        root.display()
    ))
}

pub(crate) fn missing_path(path: &Path) -> FsError {
    FsError::Path(format!("`{}` does not exist", path.display()))
}

/// The directory in which the search for the project of `path` starts.
fn start_dir(cwd: &Path, path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map_or_else(|| cwd.to_path_buf(), Path::to_path_buf)
    }
}

/// Resolves configuration and root for a single path.
///
/// # Errors
///
/// Returns [`FsError`] if an explicitly given file is missing or the
/// configuration is invalid.
pub fn load(
    cwd: &Path,
    start: &Path,
    config: Option<&Path>,
    root: Option<&Path>,
) -> Result<Project, FsError> {
    Location::find(cwd, &start_dir(cwd, start), config, root).load(root.is_some())
}

/// Resolves the configuration and root that all `paths` share. The result does
/// not depend on their order.
///
/// Also returns the paths: absolute, sorted, without duplicates, and spelled
/// below the returned root even if they reach it in another way, for example
/// through a symbolic link.
///
/// # Errors
///
/// Returns [`FsError`] if the paths belong to different projects, in addition
/// to the errors of [`load`].
pub fn load_shared(
    cwd: &Path,
    paths: &[PathBuf],
    config: Option<&Path>,
    root: Option<&Path>,
) -> Result<(Project, Vec<PathBuf>), FsError> {
    let paths: BTreeSet<PathBuf> = paths.iter().map(|path| absolute(cwd, path)).collect();
    let root = root.map(|root| absolute(cwd, root));
    let root = root.as_deref();

    // Long lists of files usually share few directories.
    let mut by_directory = BTreeMap::new();
    let mut projects: BTreeMap<Location, Members<'_>> = BTreeMap::new();
    for path in &paths {
        let dir = start_dir(cwd, path);
        let (identity, location) = by_directory.entry(dir).or_insert_with_key(|dir| {
            let location = Location::find(cwd, dir, config, root);
            (location.identity(), location)
        });
        projects
            .entry(identity.clone())
            .or_default()
            .push((location.clone(), path));
    }

    if projects.len() > 1 {
        return Err(conflict(cwd, &paths, &projects, root));
    }
    let shared = projects.values().next().and_then(|members| {
        let location = preferred_spelling(cwd, members)?;
        Some((location, members))
    });
    let Some((shared, members)) = shared else {
        return Ok((load(cwd, cwd, config, root)?, Vec::new()));
    };
    let paths: BTreeSet<PathBuf> = members
        .iter()
        .map(|(location, path)| match path.strip_prefix(&location.root) {
            Ok(rest) => shared.root.components().chain(rest.components()).collect(),
            Err(_) => to_rel(&location.root, path)
                .map_or_else(|| path.to_path_buf(), |rel| to_abs(&shared.root, &rel)),
        })
        .collect();
    let project = shared.clone().load(root.is_some())?;
    Ok((project, paths.into_iter().collect()))
}

/// Paths of one project, with the project's location as spelled by each path.
type Members<'a> = Vec<(Location, &'a PathBuf)>;

/// Chooses one spelling of a project's location independently of the order of
/// its paths. A spelling that matches the current directory is preferred,
/// because reports show paths relative to it.
fn preferred_spelling<'a>(cwd: &Path, members: &'a Members<'_>) -> Option<&'a Location> {
    members
        .iter()
        .map(|(location, _)| location)
        .min_by_key(|location| {
            let related = location.root.starts_with(cwd) || cwd.starts_with(&location.root);
            (!related, *location)
        })
}

/// Explains why `paths` cannot be checked in one run.
fn conflict(
    cwd: &Path,
    paths: &BTreeSet<PathBuf>,
    projects: &BTreeMap<Location, Members<'_>>,
    explicit_root: Option<&Path>,
) -> FsError {
    // A generated list can be long; the message has to stay readable.
    const MAX_PROJECTS: usize = 10;
    const MAX_PATHS: usize = 3;

    // Mistakes in a single path explain more than the conflict they cause.
    if let Some(root) = explicit_root
        && let Err(error) = require_directory(root)
    {
        return error;
    }
    for path in paths {
        if let Some(root) = explicit_root
            && to_rel(root, path).is_none()
        {
            return outside_root(path, root);
        }
        if !path.is_file() && !path.is_dir() {
            return missing_path(path);
        }
    }

    let mut listed: Vec<_> = projects
        .values()
        .filter_map(|members| Some((preferred_spelling(cwd, members)?, members)))
        .collect();
    listed.sort_by_key(|(location, _)| *location);
    let mut lines = vec![
        "the paths belong to different projects, but one run checks a single project:".to_owned(),
    ];
    for (location, members) in listed.iter().take(MAX_PROJECTS) {
        let config = location.config_path.as_ref().map_or_else(
            || "no configuration file".to_owned(),
            |path| format!("configuration `{}`", path.display()),
        );
        let root = location.root.display();
        lines.push(format!("  project root `{root}`, {config}:"));
        let paths = members.iter().take(MAX_PATHS);
        lines.extend(paths.map(|(_, path)| format!("    `{}`", path.display())));
        if members.len() > MAX_PATHS {
            lines.push(format!("    and {} more", members.len() - MAX_PATHS));
        }
    }
    if listed.len() > MAX_PROJECTS {
        let more = listed.len() - MAX_PROJECTS;
        let noun = if more == 1 { "project" } else { "projects" };
        lines.push(format!("  and paths of {more} more {noun}"));
    }
    lines.push(
        "run madrguard separately for each project, or pass --config together with a --root \
         that contains all paths"
            .to_owned(),
    );
    FsError::Path(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_normalizes() {
        let cwd = if cfg!(windows) {
            PathBuf::from("C:\\work")
        } else {
            PathBuf::from("/work")
        };
        let p = absolute(&cwd, Path::new("a/./b/../c.md"));
        assert_eq!(p, cwd.join("a").join("c.md"));
    }

    #[test]
    fn rel_and_abs_round_trip() {
        let root = if cfg!(windows) {
            PathBuf::from("C:\\repo")
        } else {
            PathBuf::from("/repo")
        };
        let file = root.join("docs").join("adr").join("0001 x.md");
        let rel = to_rel(&root, &file).expect("inside root");
        assert_eq!(rel.as_str(), "docs/adr/0001 x.md");
        assert_eq!(to_abs(&root, &rel), file);
        let outside = if cfg!(windows) {
            PathBuf::from("C:\\other\\x.md")
        } else {
            PathBuf::from("/other/x.md")
        };
        assert!(to_rel(&root, &outside).is_none());
    }

    /// Creates files; a path that ends in `/` is a directory.
    fn tree(paths: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        for path in paths {
            let full = dir.path().join(path);
            if path.ends_with('/') {
                fs::create_dir_all(&full).expect("mkdir");
            } else {
                fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
                fs::write(&full, "").expect("write");
            }
        }
        dir
    }

    fn permutations(items: &[PathBuf]) -> Vec<Vec<PathBuf>> {
        if items.is_empty() {
            return vec![Vec::new()];
        }
        let mut all = Vec::new();
        for (i, first) in items.iter().enumerate() {
            let mut rest = items.to_vec();
            rest.remove(i);
            for mut tail in permutations(&rest) {
                tail.insert(0, first.clone());
                all.push(tail);
            }
        }
        all
    }

    type Shared = Result<(PathBuf, Option<PathBuf>, Vec<PathBuf>), String>;

    /// Resolves every permutation and returns their common result.
    fn shared(
        cwd: &Path,
        paths: &[impl AsRef<Path>],
        config: Option<&str>,
        root: Option<&str>,
    ) -> Shared {
        let paths: Vec<PathBuf> = paths.iter().map(|p| p.as_ref().to_path_buf()).collect();
        let mut results = permutations(&paths).into_iter().map(|paths| {
            load_shared(cwd, &paths, config.map(Path::new), root.map(Path::new))
                .map(|(project, paths)| {
                    // Components are compared, so compare the text as well.
                    let text = |p: PathBuf| PathBuf::from(p.display().to_string());
                    let paths = paths.into_iter().map(text).collect();
                    (project.root, project.config_path, paths)
                })
                .map_err(|e| e.to_string())
        });
        let first = results.next().expect("one permutation");
        for other in results {
            assert_eq!(format!("{first:?}"), format!("{other:?}"));
        }
        first
    }

    fn assert_conflict(result: &Shared) {
        let message = result.as_ref().expect_err("conflict");
        assert!(message.contains("different projects"), "{message}");
    }

    #[test]
    fn projects_with_different_configurations_conflict() {
        let dir = tree(&[".git/", "a/madrguard.toml", "a/adr/", "b/adr/x.md"]);
        let at = |path: &str| absolute(dir.path(), Path::new(path)).display().to_string();
        let expected = format!(
            "the paths belong to different projects, but one run checks a single project:\n  \
             project root `{}`, no configuration file:\n    `{}`\n  \
             project root `{}`, configuration `{}`:\n    `{}`\n\
             run madrguard separately for each project, or pass --config together with a --root \
             that contains all paths",
            at("."),
            at("b/adr/x.md"),
            at("a"),
            at("a/madrguard.toml"),
            at("a/adr"),
        );
        let paths = ["a/adr", "b/adr/x.md", "./a/../a/adr/", "a/adr"];
        assert_eq!(shared(dir.path(), &paths, None, None), Err(expected));
    }

    #[test]
    fn nested_configurations_are_projects_of_their_own() {
        let dir = tree(&[
            ".git/",
            "madrguard.toml",
            "adr/",
            "docs/deep/",
            "a/madrguard.toml",
            "a/adr/",
            "a/b/c/",
        ]);
        let found = shared(dir.path(), &["adr", "docs/deep", "."], None, None);
        assert_eq!(found.expect("shared").0, dir.path());
        let found = shared(dir.path(), &["a", "a/adr", "a/b/c"], None, None);
        assert_eq!(found.expect("shared").0, dir.path().join("a"));
        assert_conflict(&shared(
            dir.path(),
            &["adr", "a/adr", "docs/deep"],
            None,
            None,
        ));
        // Also if one path contains the other.
        assert_conflict(&shared(dir.path(), &[".", "a/adr"], None, None));
    }

    #[test]
    fn git_repositories_separate_projects() {
        let dir = tree(&[
            "outer/.git/",
            "outer/adr/",
            "outer/docs/x.md",
            "outer/inner/.git",
            "outer/inner/adr/",
            "other/.git/",
            "other/adr/",
            "plain/adr/",
            "plain/more/",
        ]);
        let cwd = dir.path();
        let found = shared(cwd, &["outer/adr", "outer/docs/x.md", "outer"], None, None);
        let (root, config, _) = found.expect("one repository without configuration");
        assert_eq!((root, config), (cwd.join("outer"), None));
        assert_conflict(&shared(cwd, &["outer/adr", "other/adr"], None, None));
        assert_conflict(&shared(cwd, &["outer/adr", "outer/inner/adr"], None, None));
        assert_conflict(&shared(
            cwd,
            &["outer/adr", "plain/adr", "other/adr"],
            None,
            None,
        ));
        // A common root is enough if there is no configuration.
        let paths = ["outer/adr", "other/adr", "plain/adr"];
        let found = shared(cwd, &paths, None, Some(".")).expect("common root");
        assert_eq!(found.0, cwd);
        // The root of last resort. Skipped if the temporary directory is
        // itself part of a project.
        if find_config(cwd).is_none() && find_upwards(cwd, ".git").is_none() {
            let found = shared(cwd, &["plain/adr", "plain/more"], None, None);
            assert_eq!(found.expect("no repository").0, cwd);
        }
    }

    #[test]
    fn explicit_options_override_discovery() {
        let dir = tree(&[
            ".git/",
            "a/madrguard.toml",
            "a/adr/",
            "b/madrguard.toml",
            "b/adr/",
            "shared.toml",
            "conf/shared.toml",
        ]);
        let cwd = dir.path();
        let both = ["a/adr", "b/adr"];
        let (root, config, _) =
            shared(cwd, &both, Some("conf/shared.toml"), Some(".")).expect("both");
        assert_eq!(root, cwd);
        assert_eq!(config, Some(cwd.join("conf").join("shared.toml")));
        // The root is the directory of the given configuration.
        assert_eq!(
            shared(cwd, &both, Some("shared.toml"), None)
                .expect("config")
                .0,
            cwd
        );
        // A root alone does not choose between two configurations.
        assert_conflict(&shared(cwd, &both, None, Some(".")));

        let error = |paths: &[&str], config, root| {
            shared(cwd, paths, config, root).expect_err("invalid argument")
        };
        assert!(error(&both, Some("missing.toml"), None).contains("does not exist"));
        assert!(error(&both, None, Some("missing")).contains("is not a directory"));
        assert!(error(&both, None, Some("a")).contains("outside the project root"));
        assert!(error(&["a/adr", "typo"], None, None).contains("does not exist"));
    }

    #[test]
    fn long_lists_are_shortened() {
        let mut files = vec![".git/".to_owned()];
        for project in 10..22 {
            files.push(format!("{project}/madrguard.toml"));
            files.push(format!("{project}/a.md"));
        }
        files.extend((1..=5).map(|i| format!("10/{i}.md")));
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let dir = tree(&files);
        let mut paths: Vec<PathBuf> = files
            .iter()
            .filter(|p| p.ends_with(".md"))
            .map(PathBuf::from)
            .collect();
        let message = |paths: &[PathBuf]| {
            load_shared(dir.path(), paths, None, None)
                .expect_err("conflict")
                .to_string()
        };
        let text = message(&paths);
        assert!(text.contains("\n    and 3 more\n"), "{text}");
        assert!(
            text.contains("\n  and paths of 2 more projects\n"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 26, "{text}");
        paths.reverse();
        assert_eq!(message(&paths), text);
    }

    /// Checks that both spellings of one directory lead to one project and
    /// that the paths are returned below its root.
    fn assert_same_project(cwd: &Path, one: &Path, other: &Path) {
        let paths = [one.join("adr"), other.join("docs"), other.join("adr")];
        let (root, _, paths) = shared(cwd, &paths, None, None).expect("same project");
        assert_eq!(paths, [root.join("adr"), root.join("docs")]);
        let config = root.join(CONFIG_FILE).display().to_string();
        assert!(Path::new(&config).is_file());
    }

    #[test]
    fn spellings_of_one_project_are_equal() {
        let dir = tree(&["p/madrguard.toml", "p/adr/", "p/docs/"]);
        let project = dir.path().join("p");
        assert_same_project(dir.path(), Path::new("p"), &project);
        assert_same_project(&project, Path::new("."), Path::new("../p/adr/.."));
        // The spelling of the current directory is preferred.
        let paths = [project.canonicalize().expect("resolve"), project.clone()];
        let found = shared(&project, &paths, None, None).expect("same project");
        assert_eq!(found.0, project);
    }

    #[cfg(windows)]
    #[test]
    fn windows_spellings_of_one_project_are_equal() {
        let dir = tree(&["Proj/madrguard.toml", "Proj/adr/", "Proj/docs/"]);
        let project = dir.path().join("Proj");
        let verbatim = PathBuf::from(format!(r"\\?\{}", project.display()));
        assert_same_project(dir.path(), &project, &verbatim);
        assert_same_project(&project, Path::new("."), &verbatim);
        // `adr` and `ADR` below one root keep their spelling, as before.
        let paths = [project.join("adr"), dir.path().join("PROJ").join("docs")];
        shared(dir.path(), &paths, None, None).expect("same project");
    }

    #[test]
    fn linked_directories_are_the_same_project() {
        let dir = tree(&["real/madrguard.toml", "real/adr/", "real/docs/"]);
        let (real, link) = (dir.path().join("real"), dir.path().join("link"));
        link_directory(&real, &link);
        assert_same_project(dir.path(), &real, &link);
    }

    #[test]
    fn to_rel_resolves_linked_paths_and_rejects_escapes() {
        let dir = tree(&["real/p/adr/0001-x.md", "outside/0001-x.md"]);
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        let outside = dir.path().join("outside");
        link_directory(&real, &link);
        link_directory(&outside, &real.join("p").join("escape"));

        let root_p = real.join("p");
        let linked_doc = link.join("p/adr/0001-x.md");
        let rel = |s: &str| Some(RelPath::new(s).expect("rel"));
        assert_eq!(to_rel(&root_p, &linked_doc), rel("adr/0001-x.md"));
        assert_eq!(to_rel(&real, &linked_doc), rel("p/adr/0001-x.md"));
        assert_eq!(
            to_rel(&link.join("p"), &real.join("p/adr/0001-x.md")),
            rel("adr/0001-x.md")
        );
        // Non-existent files (such as `--stdin-filename`) still resolve through
        // their existing linked ancestor.
        assert_eq!(
            to_rel(&root_p, &link.join("p/adr/0002-new.md")),
            rel("adr/0002-new.md")
        );
        // Links that lead out of the project must still be rejected.
        assert!(to_rel(&root_p, &real.join("p/escape/0001-x.md")).is_none());
        assert!(to_rel(&root_p, &real.join("p/escape/0002-new.md")).is_none());

        let (found_root, _, found_paths) =
            shared(&real, &[linked_doc], None, Some("p")).expect("explicit root with linked path");
        assert_eq!(found_root, root_p);
        assert_eq!(found_paths, [root_p.join("adr/0001-x.md")]);
    }

    #[cfg(unix)]
    fn link_directory(original: &Path, link: &Path) {
        std::os::unix::fs::symlink(original, link).expect("symbolic link");
    }

    /// Junctions, unlike symbolic links, need no privilege.
    #[cfg(windows)]
    fn link_directory(original: &Path, link: &Path) {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, original])
            .output()
            .expect("cmd");
        assert!(output.status.success(), "{output:?}");
    }
}
