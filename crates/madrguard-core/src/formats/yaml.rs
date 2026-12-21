//! A small, span-preserving YAML node tree built on `saphyr-parser` events.
//!
//! The tree exists so that rules can check YAML structure (duplicate keys,
//! value types) with exact source positions. It is format-neutral and is
//! intended to be reused by a future YADR parser. Third-party parser types
//! never leave this module.

use std::borrow::Cow;

use saphyr_parser::{Event, Parser, ScalarStyle};

use crate::source::{LineIndex, Span};

/// How a scalar was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    /// Unquoted.
    Plain,
    /// `'single'` quoted.
    SingleQuoted,
    /// `"double"` quoted.
    DoubleQuoted,
    /// `|` literal block.
    Literal,
    /// `>` folded block.
    Folded,
}

/// A YAML node with its source span (absolute offsets in the document).
#[derive(Debug, Clone, PartialEq)]
pub enum YamlNode {
    /// A scalar value. `empty` is true when no value was written at all
    /// (as in `key:`), which YAML reads as null.
    Scalar {
        /// Scalar text after unquoting/folding.
        value: String,
        /// Quoting style.
        kind: ScalarKind,
        /// Whether the value was omitted entirely.
        empty: bool,
        /// Location.
        span: Span,
    },
    /// A sequence.
    Sequence {
        /// Items in order.
        items: Vec<YamlNode>,
        /// Location of the start of the sequence.
        span: Span,
    },
    /// A mapping. Entries keep source order and duplicates.
    Mapping {
        /// Key/value pairs in order.
        entries: Vec<(YamlNode, YamlNode)>,
        /// Location of the start of the mapping.
        span: Span,
    },
    /// An alias (`*anchor`).
    Alias {
        /// Location.
        span: Span,
    },
}

impl YamlNode {
    /// Location of the node.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            YamlNode::Scalar { span, .. }
            | YamlNode::Sequence { span, .. }
            | YamlNode::Mapping { span, .. }
            | YamlNode::Alias { span } => *span,
        }
    }

    /// The scalar text, if this is a non-empty scalar.
    #[must_use]
    pub fn as_scalar(&self) -> Option<&str> {
        match self {
            YamlNode::Scalar {
                value,
                empty: false,
                ..
            } => Some(value),
            _ => None,
        }
    }

    /// Whether this is a null value written as nothing, `~`, or `null`.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, YamlNode::Scalar { empty: true, .. })
            || matches!(self, YamlNode::Scalar { value, kind: ScalarKind::Plain, .. } if matches!(value.as_str(), "~" | "null" | "Null" | "NULL"))
    }

    /// Looks up a key in a mapping (first occurrence).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&YamlNode> {
        match self {
            YamlNode::Mapping { entries, .. } => entries
                .iter()
                .find(|(k, _)| k.as_scalar() == Some(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Short description of the node type for diagnostics.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            YamlNode::Scalar { .. } if self.is_null() => "null",
            YamlNode::Scalar { .. } => "scalar",
            YamlNode::Sequence { .. } => "sequence",
            YamlNode::Mapping { .. } => "mapping",
            YamlNode::Alias { .. } => "alias",
        }
    }
}

/// A YAML syntax error with an absolute location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    /// Parser message.
    pub message: String,
    /// Location of the error (usually empty).
    pub span: Span,
}

/// Parsed YAML text: either a root node (possibly none for empty input) or
/// a syntax error.
#[derive(Debug, Clone, PartialEq)]
pub struct YamlDocument {
    /// Root node of the first document; `None` if the input is empty.
    pub root: Option<YamlNode>,
    /// First syntax error, if any. When set, `root` is `None`.
    pub error: Option<YamlError>,
    /// True if the input contains more than one YAML document.
    pub multiple_documents: bool,
}

enum Frame {
    Seq(Vec<YamlNode>, Span),
    Map(Vec<(YamlNode, YamlNode)>, Option<YamlNode>, Span),
}

/// Parses `text`, whose first byte lies at absolute offset `base` in the
/// enclosing document.
#[must_use]
pub fn parse(text: &str, base: usize) -> YamlDocument {
    let index = LineIndex::new(text);
    let to_offset = |marker: saphyr_parser::Marker| -> usize {
        index
            .offset_of(text, marker.line(), marker.col())
            .unwrap_or(text.len())
            + base
    };

    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<YamlNode> = None;
    let mut documents = 0usize;

    for item in Parser::new_from_str(text) {
        let (event, span) = match item {
            Ok(pair) => pair,
            Err(err) => {
                let offset = to_offset(*err.marker());
                return YamlDocument {
                    root: None,
                    error: Some(YamlError {
                        message: err.info().to_owned(),
                        span: Span::empty(offset),
                    }),
                    multiple_documents: documents > 1,
                };
            }
        };
        let span = Span::new(to_offset(span.start), to_offset(span.end));
        let completed = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                None
            }
            Event::Scalar(value, style, _, _) => {
                let kind = match style {
                    ScalarStyle::SingleQuoted => ScalarKind::SingleQuoted,
                    ScalarStyle::DoubleQuoted => ScalarKind::DoubleQuoted,
                    ScalarStyle::Literal => ScalarKind::Literal,
                    ScalarStyle::Folded => ScalarKind::Folded,
                    _ => ScalarKind::Plain,
                };
                let empty = span.is_empty() && kind == ScalarKind::Plain;
                Some(YamlNode::Scalar {
                    value: Cow::into_owned(value),
                    kind,
                    empty,
                    span,
                })
            }
            Event::Alias(_) => Some(YamlNode::Alias { span }),
            Event::SequenceStart(..) => {
                stack.push(Frame::Seq(Vec::new(), span));
                None
            }
            Event::MappingStart(..) => {
                stack.push(Frame::Map(Vec::new(), None, span));
                None
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Frame::Seq(items, span)) => Some(YamlNode::Sequence { items, span }),
                _ => None,
            },
            Event::MappingEnd => match stack.pop() {
                Some(Frame::Map(entries, _, span)) => Some(YamlNode::Mapping { entries, span }),
                _ => None,
            },
            _ => None,
        };
        if let Some(node) = completed {
            match stack.last_mut() {
                Some(Frame::Seq(items, _)) => items.push(node),
                Some(Frame::Map(entries, pending, _)) => match pending.take() {
                    Some(key) => entries.push((key, node)),
                    None => *pending = Some(node),
                },
                None => {
                    if root.is_none() {
                        root = Some(node);
                    }
                }
            }
        }
    }

    YamlDocument {
        root,
        error: None,
        multiple_documents: documents > 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_mapping_with_spans() {
        let text = "status: accepted\ntags:\n  - a\n  - b\n";
        let doc = parse(text, 10);
        assert!(doc.error.is_none());
        let root = doc.root.expect("root");
        let status = root.get("status").expect("status");
        assert_eq!(status.as_scalar(), Some("accepted"));
        assert_eq!(status.span().start, 10 + 8);
        match root.get("tags") {
            Some(YamlNode::Sequence { items, .. }) => assert_eq!(items.len(), 2),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn keeps_duplicate_keys() {
        let doc = parse("a: 1\na: 2\n", 0);
        match doc.root {
            Some(YamlNode::Mapping { entries, .. }) => assert_eq!(entries.len(), 2),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn reports_syntax_error_location() {
        let text = "status: proposed\ndecision-makers: [Alice, Bob\n";
        let doc = parse(text, 4);
        let err = doc.error.expect("error");
        assert!(err.span.start >= 4);
        assert!(doc.root.is_none());
    }

    #[test]
    fn empty_value_is_null() {
        let doc = parse("status:\n", 0);
        let root = doc.root.expect("root");
        let status = root.get("status").expect("status");
        assert!(status.is_null());
        assert_eq!(status.as_scalar(), None);
    }

    #[test]
    fn multiline_values_and_unicode() {
        let text = "title: \"Zürich\"\nnotes: |\n  line one\n  line two\n";
        let doc = parse(text, 0);
        let root = doc.root.expect("root");
        assert_eq!(
            root.get("title").and_then(YamlNode::as_scalar),
            Some("Zürich")
        );
        assert_eq!(
            root.get("notes").and_then(YamlNode::as_scalar),
            Some("line one\nline two\n")
        );
        let notes = root.get("notes").expect("notes");
        assert_eq!(&text[notes.span().start..notes.span().start + 1], "|");
    }

    #[test]
    fn empty_input_has_no_root() {
        let doc = parse("", 0);
        assert!(doc.root.is_none());
        assert!(doc.error.is_none());
    }
}
