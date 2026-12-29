//! Checks that the documentation names the current version of madrguard wherever
//! readers copy a container image or a release tag. Historical versions in the
//! changelog and in the ADRs are not checked.

use std::fs;
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Followed by the rest of the image name and a tag.
const IMAGE: &str = "ghcr.io/ungerts/madrguard";

/// Followed by a release tag such as `v1.2.3`.
const BEFORE_RELEASE_TAG: &[&str] = &[
    "github.com/ungerts/madrguard/releases/download/",
    "github.com/ungerts/madrguard/releases/tag/",
    "--tag ",
    "--tag=",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The Markdown files below `dir`, without the ADRs.
fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            if !path.ends_with("docs/decisions") {
                collect(&path, files);
            }
        } else if path.extension().is_some_and(|e| e == "md") {
            files.push(path);
        }
    }
}

/// The start of `text` that can be a tag, without the end of a sentence.
fn tag(text: &str) -> &str {
    let is_tag = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let end = text.find(|c| !is_tag(c)).unwrap_or(text.len());
    text[..end].trim_end_matches('.')
}

/// The versions of images and release tags in `text`, with their line numbers.
/// Images without a tag, the tag `latest` and placeholders are left out.
fn versions(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        for (at, _) in line.match_indices(IMAGE) {
            let rest = &line[at + IMAGE.len()..];
            let rest = rest.strip_prefix("-server").unwrap_or(rest);
            let version = rest.strip_prefix(':').map_or("", tag);
            if !matches!(version, "" | "latest") {
                found.push((index + 1, version));
            }
        }
        for marker in BEFORE_RELEASE_TAG {
            for (at, _) in line.match_indices(marker) {
                let version = tag(&line[at + marker.len()..]).strip_prefix('v');
                if let Some(version) = version.filter(|v| v.starts_with(|c: char| c.is_numeric())) {
                    found.push((index + 1, version));
                }
            }
        }
    }
    found
}

#[test]
fn documentation_names_the_current_version() {
    let root = root();
    let mut files = vec![root.join("README.md"), root.join("CONTRIBUTING.md")];
    collect(&root.join("docs"), &mut files);
    let mut failures = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let name = file.strip_prefix(&root).expect("below the root").display();
        for (line, version) in versions(&text) {
            if version != VERSION {
                failures.push(format!(
                    "{name}:{line}: names version {version}, but the workspace has version \
                     {VERSION}; update it as described under \"Releasing\" in CONTRIBUTING.md"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[test]
fn readme_names_a_version() {
    // Otherwise, the test above could pass because it recognizes nothing.
    let readme = fs::read_to_string(root().join("README.md")).expect("README.md");
    assert!(!versions(&readme).is_empty());
}

#[test]
fn versions_are_recognized() {
    let text = "docker run ghcr.io/ungerts/madrguard:1.2.3 check\n\
                `ghcr.io/ungerts/madrguard-server:1.3`, ghcr.io/ungerts/madrguard:1.0.0-rc.1.\n\
                cargo install --git https://github.com/ungerts/madrguard --tag v0.1.0 madrguard-cli\n\
                <https://github.com/ungerts/madrguard/releases/download/v0.2.0/SHA256SUMS>";
    let expected = [
        (1, "1.2.3"),
        (2, "1.3"),
        (2, "1.0.0-rc.1"),
        (3, "0.1.0"),
        (4, "0.2.0"),
    ];
    assert_eq!(versions(text), expected);

    let text = "ghcr.io/ungerts/madrguard ghcr.io/ungerts/madrguard-server:latest\n\
                ghcr.io/ungerts/madrguard:<version> docker build --tag madrguard .";
    assert_eq!(versions(text), []);
}
