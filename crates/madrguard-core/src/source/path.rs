use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A normalized, project-relative path using `/` as separator.
///
/// `RelPath` gives every platform (Windows, Unix, WebAssembly) the same path
/// semantics inside the core. It never contains `.` or `..` segments, empty
/// segments, or a leading `/`. The project root itself is the empty path.
///
/// Backslashes are ordinary characters here, exactly as they are in URLs and
/// in Markdown link destinations on GitHub; native adapters are responsible
/// for converting platform paths into `RelPath`s.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(String);

/// Error produced when a path cannot be represented as a [`RelPath`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathError {
    /// The path climbs above the project root via `..`.
    #[error("path `{0}` escapes the project root")]
    EscapesRoot(String),
    /// The path is absolute where a relative path was required.
    #[error("path `{0}` is absolute")]
    Absolute(String),
}

impl RelPath {
    /// The project root.
    #[must_use]
    pub fn root() -> Self {
        Self(String::new())
    }

    /// Parses and normalizes a relative path such as `docs/adr/0001-x.md`.
    ///
    /// `.` segments and empty segments are removed and `..` is resolved.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::Absolute`] for paths starting with `/` and
    /// [`PathError::EscapesRoot`] if `..` would leave the root.
    pub fn new(path: &str) -> Result<Self, PathError> {
        if path.starts_with('/') {
            return Err(PathError::Absolute(path.to_owned()));
        }
        Self::root().join(path)
    }

    /// Resolves `relative` against this path, treated as a directory.
    ///
    /// # Errors
    ///
    /// Returns [`PathError::EscapesRoot`] if `..` would leave the root.
    pub fn join(&self, relative: &str) -> Result<Self, PathError> {
        let mut segments: Vec<&str> = self.segments().collect();
        for segment in relative.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    if segments.pop().is_none() {
                        return Err(PathError::EscapesRoot(relative.to_owned()));
                    }
                }
                other => segments.push(other),
            }
        }
        Ok(Self(segments.join("/")))
    }

    /// Path segments, root yields none.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|s| !s.is_empty())
    }

    /// The path as a `/`-separated string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is the project root.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The parent directory (root for top-level entries, `None` for root).
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        Some(match self.0.rfind('/') {
            Some(idx) => Self(self.0[..idx].to_owned()),
            None => Self::root(),
        })
    }

    /// The final segment.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        self.segments().last()
    }

    /// The extension of the final segment, without the dot.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name()?;
        let idx = name.rfind('.')?;
        (idx > 0).then(|| &name[idx + 1..])
    }

    /// Whether `self` lies inside directory `dir` (or equals it).
    #[must_use]
    pub fn starts_with(&self, dir: &RelPath) -> bool {
        dir.is_root()
            || self.0 == dir.0
            || (self.0.starts_with(&dir.0) && self.0.as_bytes().get(dir.0.len()) == Some(&b'/'))
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_root() {
            f.write_str(".")
        } else {
            f.write_str(&self.0)
        }
    }
}

impl std::borrow::Borrow<str> for RelPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RelPath {
    type Error = PathError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(&value)
    }
}

impl From<RelPath> for String {
    fn from(value: RelPath) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> RelPath {
        RelPath::new(s).expect("valid path")
    }

    #[test]
    fn normalizes_segments() {
        assert_eq!(p("./docs//adr/./x.md").as_str(), "docs/adr/x.md");
        assert_eq!(p("docs/adr/../x.md").as_str(), "docs/x.md");
        assert!(p("").is_root());
    }

    #[test]
    fn rejects_escape_and_absolute() {
        assert!(matches!(
            RelPath::new("../x"),
            Err(PathError::EscapesRoot(_))
        ));
        assert!(matches!(RelPath::new("/x"), Err(PathError::Absolute(_))));
    }

    #[test]
    fn join_resolves_against_directory() {
        let dir = p("docs/adr");
        assert_eq!(
            dir.join("../images/a b.png").map(|x| x.0),
            Ok("docs/images/a b.png".to_owned())
        );
        assert!(dir.join("../../../x").is_err());
    }

    #[test]
    fn parent_name_extension() {
        let path = p("docs/adr/0001-use-x.md");
        assert_eq!(path.parent(), Some(p("docs/adr")));
        assert_eq!(path.file_name(), Some("0001-use-x.md"));
        assert_eq!(path.extension(), Some("md"));
        assert_eq!(p("x.md").parent(), Some(RelPath::root()));
        assert_eq!(p(".gitkeep").extension(), None);
    }

    #[test]
    fn starts_with_is_segment_aware() {
        assert!(p("docs/adr/x.md").starts_with(&p("docs")));
        assert!(!p("docsx/a.md").starts_with(&p("docs")));
        assert!(p("a.md").starts_with(&RelPath::root()));
    }

    #[test]
    fn backslash_is_not_a_separator() {
        assert_eq!(p("a\\b.md").segments().count(), 1);
    }
}
