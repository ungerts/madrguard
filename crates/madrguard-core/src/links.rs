//! Classification and resolution of link destinations.
//!
//! The same semantics apply on every platform: `/x` is resolved against the
//! project root (as GitHub does), drive letters, UNC paths, `file:` URLs and
//! `~` are non-portable absolute file system references, and backslashes
//! are never path separators.

use serde::Serialize;

use crate::model::{AdrId, Reference, ReferenceTarget};
use crate::source::{RelPath, SourceDocument, Span};

/// Link syntax kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkKind {
    /// `[text](dest)` and reference/auto links.
    Link,
    /// `![alt](dest)`.
    Image,
}

/// A link or image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Link or image.
    pub kind: LinkKind,
    /// Destination as written, with Markdown escapes resolved.
    pub destination: String,
    /// Plain text of the link label or alt text.
    pub text: String,
    /// Location of the whole link.
    pub span: Span,
    /// Whether the destination comes from a reference definition.
    pub reference_style: bool,
}

/// The references of an ADR, built from its links: external URLs, other ADRs
/// (numbered files in an ADR format) and other local files. Links that cannot
/// be resolved because the document's path is unknown are left out.
pub(crate) fn references(links: &[Link], document: &SourceDocument) -> Vec<Reference> {
    links
        .iter()
        .filter_map(|link| {
            let target = match classify_in(&link.destination, document).ok()? {
                LinkTarget::External(url) => ReferenceTarget::External { url },
                LinkTarget::Local { path, .. } => {
                    let is_adr = path
                        .extension()
                        .and_then(crate::formats::InputFormat::from_extension)
                        .is_some()
                        && path.file_name().and_then(AdrId::from_file_name).is_some();
                    if is_adr {
                        ReferenceTarget::Adr { path }
                    } else {
                        ReferenceTarget::Local { path }
                    }
                }
                _ => return None,
            };
            Some(Reference {
                target,
                span: link.span,
            })
        })
        .collect()
}

/// What a link destination refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// An `http`/`https` URL.
    External(String),
    /// An anchor in the same document (`#heading`).
    Fragment(String),
    /// A file or directory in the project.
    Local {
        /// Resolved project-relative path.
        path: RelPath,
        /// Fragment after `#`, percent-decoded.
        anchor: Option<String>,
        /// Whether the destination started with `/` (project-root-relative).
        root_relative: bool,
    },
    /// A path that leaves the project root via `..`.
    OutsideProject(String),
    /// An absolute or otherwise machine-specific file system reference.
    NonPortable(NonPortableKind),
    /// A URL with a scheme that is not checked (`mailto:`, `tel:`, ...), or
    /// an empty destination.
    Unchecked,
}

/// Why a destination is not portable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonPortableKind {
    /// `C:\...` or `C:/...`.
    DriveLetter,
    /// `\\server\share`.
    Unc,
    /// `file://...`.
    FileUrl,
    /// `~/...`.
    HomeDirectory,
    /// A relative path that uses `\` as a separator.
    Backslash,
}

impl NonPortableKind {
    /// Human-readable explanation.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            NonPortableKind::DriveLetter => "an absolute Windows path with a drive letter",
            NonPortableKind::Unc => "a UNC network path",
            NonPortableKind::FileUrl => "a `file:` URL",
            NonPortableKind::HomeDirectory => "a path relative to a home directory",
            NonPortableKind::Backslash => "a path with backslashes as separators",
        }
    }
}

/// Classifies `destination`, written in the document at `document`.
#[must_use]
pub fn classify(destination: &str, document: &RelPath) -> LinkTarget {
    let dest = destination.trim();
    if dest.is_empty() {
        return LinkTarget::Unchecked;
    }
    if let Some(fragment) = dest.strip_prefix('#') {
        return LinkTarget::Fragment(percent_decode(fragment));
    }
    if dest.starts_with("\\\\") {
        return LinkTarget::NonPortable(NonPortableKind::Unc);
    }
    if dest.starts_with("~/") || dest.starts_with("~\\") {
        return LinkTarget::NonPortable(NonPortableKind::HomeDirectory);
    }
    let bytes = dest.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || matches!(bytes[2], b'\\' | b'/'))
    {
        return LinkTarget::NonPortable(NonPortableKind::DriveLetter);
    }
    if let Some(scheme) = scheme(dest) {
        return match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" => LinkTarget::External(dest.to_owned()),
            "file" => LinkTarget::NonPortable(NonPortableKind::FileUrl),
            _ => LinkTarget::Unchecked,
        };
    }
    if dest.starts_with("//") {
        // Protocol-relative URL; the scheme depends on the viewer.
        return LinkTarget::Unchecked;
    }

    let (path_part, anchor) = split_local(dest);
    if path_part.contains('\\') {
        return LinkTarget::NonPortable(NonPortableKind::Backslash);
    }
    let decoded = percent_decode(path_part);
    let (base, relative, root_relative) = match decoded.strip_prefix('/') {
        Some(rest) => (RelPath::root(), rest.to_owned(), true),
        None => (
            document.parent().unwrap_or_default(),
            decoded.clone(),
            false,
        ),
    };
    match base.join(&relative) {
        Ok(path) => LinkTarget::Local {
            path,
            anchor,
            root_relative,
        },
        Err(_) => LinkTarget::OutsideProject(decoded),
    }
}

/// A relative destination in a document whose path is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnresolvedTarget {
    /// The path as written, percent-decoded.
    pub path: String,
    /// Fragment after `#`, percent-decoded.
    pub anchor: Option<String>,
}

/// Like [`classify`], for a document whose path may be unknown.
///
/// # Errors
///
/// Returns [`UnresolvedTarget`] for a relative destination if the path of
/// `document` is unknown: neither its target nor whether it stays inside the
/// project can be determined.
pub(crate) fn classify_in(
    destination: &str,
    document: &SourceDocument,
) -> Result<LinkTarget, UnresolvedTarget> {
    let Some(path) = document.known_path() else {
        // The result does not depend on the directory, except for these two.
        return match classify(destination, &RelPath::root()) {
            LinkTarget::Local {
                root_relative: false,
                ..
            } => Err(unresolved(destination)),
            LinkTarget::OutsideProject(path) if !path.starts_with('/') => {
                Err(unresolved(destination))
            }
            target => Ok(target),
        };
    };
    Ok(classify(destination, path))
}

fn unresolved(destination: &str) -> UnresolvedTarget {
    let (path, anchor) = split_local(destination.trim());
    UnresolvedTarget {
        path: percent_decode(path),
        anchor,
    }
}

/// Splits a local destination into its path as written, without query, and
/// its decoded fragment.
fn split_local(dest: &str) -> (&str, Option<String>) {
    let (path, anchor) = match dest.split_once('#') {
        Some((p, a)) => (p, Some(percent_decode(a))),
        None => (dest, None),
    };
    (path.split_once('?').map_or(path, |(p, _)| p), anchor)
}

fn scheme(dest: &str) -> Option<&str> {
    let colon = dest.find(':')?;
    let candidate = &dest[..colon];
    let mut chars = candidate.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic()
        && candidate.len() > 1
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then_some(candidate)
}

/// Decodes `%XX` sequences as UTF-8; invalid sequences are kept verbatim.
#[must_use]
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> RelPath {
        RelPath::new("docs/decisions/0001-x.md").expect("path")
    }

    fn local(path: &str, anchor: Option<&str>, root_relative: bool) -> LinkTarget {
        LinkTarget::Local {
            path: RelPath::new(path).expect("path"),
            anchor: anchor.map(str::to_owned),
            root_relative,
        }
    }

    #[test]
    fn relative_paths_resolve_against_document_directory() {
        assert_eq!(
            classify("0002-y.md", &doc()),
            local("docs/decisions/0002-y.md", None, false)
        );
        assert_eq!(
            classify("../images/a%20b.png", &doc()),
            local("docs/images/a b.png", None, false)
        );
        assert_eq!(
            classify("0002-y.md#decision-outcome", &doc()),
            local("docs/decisions/0002-y.md", Some("decision-outcome"), false)
        );
    }

    #[test]
    fn root_relative_paths_are_platform_independent() {
        assert_eq!(
            classify("/README.md", &doc()),
            local("README.md", None, true)
        );
        assert_eq!(
            classify("/home/alice/results.csv", &doc()),
            local("home/alice/results.csv", None, true)
        );
    }

    #[test]
    fn non_portable_paths() {
        assert_eq!(
            classify("C:\\data\\x.csv", &doc()),
            LinkTarget::NonPortable(NonPortableKind::DriveLetter)
        );
        assert_eq!(
            classify("c:/data/x.csv", &doc()),
            LinkTarget::NonPortable(NonPortableKind::DriveLetter)
        );
        assert_eq!(
            classify("\\\\srv\\share", &doc()),
            LinkTarget::NonPortable(NonPortableKind::Unc)
        );
        assert_eq!(
            classify("file:///etc/hosts", &doc()),
            LinkTarget::NonPortable(NonPortableKind::FileUrl)
        );
        assert_eq!(
            classify("~/notes.md", &doc()),
            LinkTarget::NonPortable(NonPortableKind::HomeDirectory)
        );
        assert_eq!(
            classify("images\\a.png", &doc()),
            LinkTarget::NonPortable(NonPortableKind::Backslash)
        );
    }

    #[test]
    fn urls_fragments_and_other_schemes() {
        assert_eq!(
            classify("https://example.org/x", &doc()),
            LinkTarget::External("https://example.org/x".into())
        );
        assert_eq!(
            classify("#Considered%20Options", &doc()),
            LinkTarget::Fragment("Considered Options".into())
        );
        assert_eq!(classify("mailto:a@b.c", &doc()), LinkTarget::Unchecked);
        assert_eq!(
            classify("//cdn.example.org/x", &doc()),
            LinkTarget::Unchecked
        );
        assert_eq!(classify("", &doc()), LinkTarget::Unchecked);
    }

    #[test]
    fn escaping_the_root_is_detected() {
        assert!(matches!(
            classify("../../../x.md", &doc()),
            LinkTarget::OutsideProject(_)
        ));
    }

    #[test]
    fn relative_paths_need_the_path_of_the_document() {
        let text = |path| SourceDocument::new(path, "");
        let unnamed = SourceDocument::without_path(doc(), "");
        for (destination, path, anchor) in [
            ("0002-y.md", "0002-y.md", None),
            ("./a%20b.md?raw=true#c%20d", "./a b.md", Some("c d")),
            ("../../../../x.md#y", "../../../../x.md", Some("y")),
            ("?raw=true", "", None),
        ] {
            assert_eq!(
                classify_in(destination, &unnamed),
                Err(UnresolvedTarget {
                    path: path.to_owned(),
                    anchor: anchor.map(str::to_owned),
                })
            );
            assert_eq!(
                classify_in(destination, &text(doc())),
                Ok(classify(destination, &doc()))
            );
        }
        // Everything else is independent of the document's location.
        for destination in [
            "",
            "#x",
            "/README.md#x",
            "/../x.md",
            "https://example.org/x",
            "mailto:a@b.c",
            "//cdn.example.org/x",
            "C:\\x.md",
            "~/x.md",
            "images\\a.png",
        ] {
            assert_eq!(
                classify_in(destination, &unnamed),
                Ok(classify(destination, &doc()))
            );
        }
    }

    #[test]
    fn query_is_ignored_for_local_paths() {
        assert_eq!(
            classify("x.png?raw=true", &doc()),
            local("docs/decisions/x.png", None, false)
        );
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("%C3%BCber%20x"), "über x");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
