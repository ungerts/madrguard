use std::path::Path;

use madrguard_core::Report;
use madrguard_core::output::sarif::{SarifLog, encode_uri_path};

use super::{RenderContext, Renderer};

/// SARIF 2.1.0 log. Artifact URIs are project-relative against `%SRCROOT%`,
/// which is declared as the project root's `file:` URI.
#[derive(Debug)]
pub struct Sarif;

impl Renderer for Sarif {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let log =
            SarifLog::new(report, ctx.fail_on, ctx.fixes_applied).with_root_uri(file_uri(ctx.root));
        let mut text =
            serde_json::to_string_pretty(&log).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        text.push('\n');
        text
    }
}

/// The `file:` URI of an absolute directory, ending in `/`.
fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    // On Unix a backslash is an ordinary file name character.
    let raw = if cfg!(windows) {
        raw.replace('\\', "/")
    } else {
        raw.into_owned()
    };
    // Verbatim prefixes from canonicalization on Windows.
    let raw = raw
        .strip_prefix("//?/UNC/")
        .map(|unc| format!("//{unc}"))
        .or_else(|| raw.strip_prefix("//?/").map(str::to_owned))
        .unwrap_or(raw);
    let mut uri = if let Some(unc) = raw.strip_prefix("//") {
        // `//server/share/dir` → `file://server/share/dir`
        format!("file://{}", encode_uri_path(unc))
    } else if let Some(absolute) = raw.strip_prefix('/') {
        format!("file:///{}", encode_uri_path(absolute))
    } else {
        // A drive path such as `C:/dir`; the drive colon stays unencoded.
        match raw.split_once(':') {
            Some((drive, rest))
                if drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic()) =>
            {
                format!("file:///{drive}:{}", encode_uri_path(rest))
            }
            _ => format!("file:///{}", encode_uri_path(&raw)),
        }
    };
    if !uri.ends_with('/') {
        uri.push('/');
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_of_absolute_paths() {
        assert_eq!(
            file_uri(Path::new("/home/me/my project")),
            "file:///home/me/my%20project/"
        );
        assert_eq!(file_uri(Path::new("/")), "file:///");
    }

    #[cfg(windows)]
    #[test]
    fn file_uris_of_windows_paths() {
        assert_eq!(
            file_uri(Path::new(r"C:\Users\me\adr ä")),
            "file:///C:/Users/me/adr%20%C3%A4/"
        );
        assert_eq!(file_uri(Path::new(r"\\?\C:\repo")), "file:///C:/repo/");
        assert_eq!(
            file_uri(Path::new(r"\\server\share\repo")),
            "file://server/share/repo/"
        );
        assert_eq!(
            file_uri(Path::new(r"\\?\UNC\server\share")),
            "file://server/share/"
        );
    }
}
