//! Configuration discovery and project root resolution.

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

/// Resolves configuration and root.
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
    let start_dir = if start.is_dir() {
        start.to_path_buf()
    } else {
        start
            .parent()
            .map_or_else(|| cwd.to_path_buf(), Path::to_path_buf)
    };

    let config_path = match config {
        Some(path) => {
            let path = absolute(cwd, path);
            if !path.is_file() {
                return Err(FsError::Path(format!(
                    "configuration file `{}` does not exist",
                    path.display()
                )));
            }
            Some(path)
        }
        None => find_config(&start_dir),
    };

    let config = match &config_path {
        Some(path) => {
            let text = fs::read_to_string(path).map_err(|e| {
                config_error(path, format!("cannot read `{}`: {e}", path.display()))
            })?;
            Config::from_toml_str(&text)
                .map_err(|e| config_error(path, format!("{}: {e}", path.display())))?
        }
        None => Config::default(),
    };

    let root = match root {
        Some(root) => {
            let root = absolute(cwd, root);
            if !root.is_dir() {
                return Err(FsError::Path(format!(
                    "project root `{}` is not a directory",
                    root.display()
                )));
            }
            root
        }
        None => config_path
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| {
                find_upwards(&start_dir, ".git").and_then(|g| g.parent().map(Path::to_path_buf))
            })
            .unwrap_or_else(|| cwd.to_path_buf()),
    };

    Ok(Project {
        root,
        config,
        config_path,
    })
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
}
