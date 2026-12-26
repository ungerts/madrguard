//! Conversion between `file:` URIs and paths.
//!
//! Editors spell the same file differently: `file:///c%3A/x.md` and
//! `file:///C:/x.md` are one path. Files are therefore identified by path,
//! and answers repeat the URI the editor used.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use lsp_types::Uri;
use madrguard_fs::project::absolute;

/// The path of a `file:` URI, or `None` for other schemes and URIs that name
/// no path on this platform.
pub fn to_path(uri: &Uri) -> Option<PathBuf> {
    let rest = strip_scheme(uri.as_str())?;
    // A query or fragment is not part of the path.
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let (host, path) = match rest.strip_prefix("//") {
        Some(rest) => rest.split_at(rest.find('/')?),
        None => ("", rest),
    };
    let path = percent_decode(path)?;
    let host = percent_decode(host)?;
    let host = if host.eq_ignore_ascii_case("localhost") {
        ""
    } else {
        host.as_str()
    };
    let path = native_path(host, &path)?;
    // Removes `.` and `..`; the path is absolute already.
    path.is_absolute().then(|| absolute(Path::new(""), &path))
}

fn strip_scheme(uri: &str) -> Option<&str> {
    let (scheme, rest) = uri.split_once(':')?;
    scheme.eq_ignore_ascii_case("file").then_some(rest)
}

#[cfg(windows)]
fn native_path(host: &str, path: &str) -> Option<PathBuf> {
    if !host.is_empty() {
        return Some(PathBuf::from(format!(
            r"\\{host}{}",
            path.replace('/', r"\")
        )));
    }
    let path = path.strip_prefix('/')?;
    let (drive, rest) = path.split_at_checked(1)?;
    // The drive letter is normalized, so that paths can be compared.
    (drive.as_bytes()[0].is_ascii_alphabetic() && rest.starts_with(':')).then(|| {
        PathBuf::from(format!(
            "{}{}",
            drive.to_ascii_uppercase(),
            rest.replace('/', r"\")
        ))
    })
}

#[cfg(not(windows))]
fn native_path(host: &str, path: &str) -> Option<PathBuf> {
    host.is_empty().then(|| PathBuf::from(path))
}

/// The `file:` URI of an absolute path.
pub fn from_path(path: &Path) -> Option<Uri> {
    let path = path.to_str()?;
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let mut uri = String::from("file:");
    if !path.starts_with("//") {
        uri.push_str("//");
        if !path.starts_with('/') {
            uri.push('/');
        }
    }
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                uri.push(char::from(byte));
            }
            _ => {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
    }
    uri.parse().ok()
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            out.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(uri: &str) -> Option<PathBuf> {
        to_path(&uri.parse().expect("valid URI"))
    }

    #[test]
    fn other_schemes_have_no_path() {
        assert_eq!(path("untitled:Untitled-1"), None);
        assert_eq!(path("https://example.com/x.md"), None);
        assert_eq!(path("file:///%FF.md"), None);
    }

    #[cfg(windows)]
    #[test]
    fn spellings_of_a_windows_path_are_equal() {
        let expected = PathBuf::from(r"C:\My ADRs\Größe #1.md");
        for uri in [
            "file:///c%3A/My%20ADRs/Gr%C3%B6%C3%9Fe%20%231.md",
            "file:///C:/My%20ADRs/Gr%C3%B6%C3%9Fe%20%231.md",
            "file://localhost/C:/x/../My%20ADRs/./Gr%C3%B6%C3%9Fe%20%231.md",
        ] {
            assert_eq!(path(uri), Some(expected.clone()), "{uri}");
        }
        assert_eq!(path("file:///no-drive/x.md"), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_round_trip() {
        for original in [r"C:\My ADRs\Größe #1%.md", r"\\server\share\0001-x.md"] {
            let uri = from_path(Path::new(original)).expect("URI");
            assert_eq!(to_path(&uri), Some(PathBuf::from(original)), "{uri:?}");
        }
        let uri = from_path(Path::new(r"\\server\share\x.md")).expect("URI");
        assert_eq!(uri.as_str(), "file://server/share/x.md");
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_round_trip() {
        let original = Path::new("/my adrs/Größe #1%.md");
        let uri = from_path(original).expect("URI");
        assert_eq!(
            uri.as_str(),
            "file:///my%20adrs/Gr%C3%B6%C3%9Fe%20%231%25.md"
        );
        assert_eq!(to_path(&uri).as_deref(), Some(original));
        assert_eq!(path("file:///a/../b.md"), Some(PathBuf::from("/b.md")));
        assert_eq!(path("file://server/x.md"), None);
    }
}
