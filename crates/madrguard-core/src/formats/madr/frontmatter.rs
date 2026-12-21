//! Detection and extraction of YAML front matter in Markdown documents.

use crate::formats::yaml::{self, YamlDocument};
use crate::source::Span;

/// YAML front matter delimited by `---` lines at the start of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct FrontMatter {
    /// The whole block including both delimiter lines.
    pub span: Span,
    /// The YAML text between the delimiters.
    pub content_span: Span,
    /// The parsed YAML.
    pub yaml: YamlDocument,
}

/// Result of looking for front matter.
#[derive(Debug, Clone, PartialEq)]
pub enum FrontMatterScan {
    /// The document does not start with a `---` line.
    Absent,
    /// Front matter was found; the Markdown body starts at `body_start`.
    Present {
        /// The front matter.
        front_matter: FrontMatter,
        /// Offset at which the Markdown body begins.
        body_start: usize,
    },
    /// An opening `---` line without a closing delimiter.
    Unterminated {
        /// Span of the opening delimiter line.
        opening: Span,
    },
}

/// Splits off front matter. A UTF-8 BOM before the opening delimiter is
/// tolerated. The closing delimiter is `---` or `...`, optionally followed by
/// trailing whitespace.
#[must_use]
pub fn scan(text: &str) -> FrontMatterScan {
    let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let Some((first_line, mut pos)) = next_line(text, start) else {
        return FrontMatterScan::Absent;
    };
    if first_line.trim_end() != "---" {
        return FrontMatterScan::Absent;
    }
    let opening = Span::new(
        start,
        start + first_line.trim_end_matches(['\r', '\n']).len(),
    );
    let content_start = pos;
    while let Some((line, next)) = next_line(text, pos) {
        let trimmed = line.trim_end();
        if trimmed == "---" || trimmed == "..." {
            let content_span = Span::new(content_start, pos);
            let content = &text[content_start..pos];
            let yaml = yaml::parse(content, content_start);
            return FrontMatterScan::Present {
                front_matter: FrontMatter {
                    span: Span::new(start, pos + line.trim_end_matches(['\r', '\n']).len()),
                    content_span,
                    yaml,
                },
                body_start: next,
            };
        }
        pos = next;
    }
    FrontMatterScan::Unterminated { opening }
}

/// Returns the line starting at `pos` (including its terminator) and the
/// offset of the following line.
fn next_line(text: &str, pos: usize) -> Option<(&str, usize)> {
    if pos >= text.len() {
        return None;
    }
    let rest = &text[pos..];
    let end = rest.find('\n').map_or(rest.len(), |i| i + 1);
    Some((&rest[..end], pos + end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_without_delimiter() {
        assert_eq!(scan("# Title\n"), FrontMatterScan::Absent);
        assert_eq!(scan(""), FrontMatterScan::Absent);
        assert_eq!(scan("----\n"), FrontMatterScan::Absent);
    }

    #[test]
    fn extracts_front_matter_lf_and_crlf() {
        for nl in ["\n", "\r\n"] {
            let text = format!("---{nl}status: accepted{nl}---{nl}# T{nl}");
            let FrontMatterScan::Present {
                front_matter,
                body_start,
            } = scan(&text)
            else {
                panic!("expected front matter");
            };
            assert_eq!(&text[body_start..], format!("# T{nl}"));
            assert_eq!(
                front_matter.content_span.slice(&text),
                Some(format!("status: accepted{nl}").as_str())
            );
            let root = front_matter.yaml.root.expect("root");
            assert_eq!(
                root.get("status").and_then(|n| n.as_scalar()),
                Some("accepted")
            );
        }
    }

    #[test]
    fn tolerates_bom_and_dot_terminator() {
        let text = "\u{feff}---\na: b\n...\nbody";
        assert!(matches!(scan(text), FrontMatterScan::Present { .. }));
    }

    #[test]
    fn reports_unterminated() {
        let text = "---\nstatus: accepted\n# Title\n";
        assert_eq!(
            scan(text),
            FrontMatterScan::Unterminated {
                opening: Span::new(0, 3)
            }
        );
    }

    #[test]
    fn empty_front_matter() {
        let FrontMatterScan::Present { front_matter, .. } = scan("---\n---\n") else {
            panic!("expected front matter");
        };
        assert!(front_matter.yaml.root.is_none());
        assert!(front_matter.yaml.error.is_none());
    }
}
