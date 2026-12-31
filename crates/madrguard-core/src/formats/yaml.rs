//! A small, span-preserving YAML node tree built on `saphyr-parser` events.
//!
//! The tree exists so that rules can check YAML structure (duplicate keys,
//! value types) with exact source positions. It is format-neutral and is
//! shared by MADR front matter and the YADR parser. Third-party parser types
//! never leave this module.

use std::borrow::Cow;
use std::collections::HashMap;

use saphyr_parser::{Event, Marker, Parser, ScalarStyle};

use crate::source::{LineIndex, Span};

/// Maximum nesting of sequences and mappings. The tree is walked and dropped
/// recursively, so unlimited nesting would let a small document exhaust the
/// stack, which aborts the process of every front end.
const MAX_DEPTH: usize = 100;

/// Maximum total size in bytes of the texts recorded for aliases. Without a
/// limit, many aliases to one long text would take quadratic memory.
const MAX_ALIAS_TEXT: usize = 1024 * 1024;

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
        /// Anchor name (`&name`), if the node is anchored.
        anchor: Option<String>,
        /// Location.
        span: Span,
    },
    /// A sequence.
    Sequence {
        /// Items in order.
        items: Vec<YamlNode>,
        /// Anchor name (`&name`), if the node is anchored.
        anchor: Option<String>,
        /// Location of the start of the sequence.
        span: Span,
    },
    /// A mapping. Entries keep source order and duplicates.
    Mapping {
        /// Key/value pairs in order.
        entries: Vec<(YamlNode, YamlNode)>,
        /// Anchor name (`&name`), if the node is anchored.
        anchor: Option<String>,
        /// Location of the start of the mapping.
        span: Span,
    },
    /// An alias (`*anchor`). Aliases are not expanded into copies of the
    /// anchored node, which keeps the tree linear in the input size; the
    /// text of an anchored scalar is recorded instead.
    Alias {
        /// Name of the referenced anchor.
        name: String,
        /// Text of the referenced node if it is a non-empty scalar.
        value: Option<String>,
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
            | YamlNode::Alias { span, .. } => *span,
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

    /// The scalar text, following an alias to an anchored scalar.
    #[must_use]
    pub fn as_resolved_scalar(&self) -> Option<&str> {
        match self {
            YamlNode::Alias { value, .. } => value.as_deref(),
            _ => self.as_scalar(),
        }
    }

    /// The anchor name of an anchored node.
    #[must_use]
    pub fn anchor(&self) -> Option<&str> {
        match self {
            YamlNode::Scalar { anchor, .. }
            | YamlNode::Sequence { anchor, .. }
            | YamlNode::Mapping { anchor, .. } => anchor.as_deref(),
            YamlNode::Alias { .. } => None,
        }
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

    /// Visits this node and all nodes below it (keys and values), in source
    /// order.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a YamlNode)) {
        visit(self);
        match self {
            YamlNode::Sequence { items, .. } => {
                for item in items {
                    item.walk(visit);
                }
            }
            YamlNode::Mapping { entries, .. } => {
                for (key, value) in entries {
                    key.walk(visit);
                    value.walk(visit);
                }
            }
            _ => {}
        }
    }

    /// Visits every key that repeats an earlier key of the same mapping, in
    /// this node and all nodes below it. `visit` receives the key's text, its
    /// location and the location of the first occurrence. Only the text counts,
    /// not the quoting. Omitted keys, aliases and collections are ignored.
    pub(crate) fn walk_duplicate_keys<'a>(&'a self, visit: &mut dyn FnMut(&'a str, Span, Span)) {
        self.walk(&mut |node| {
            let YamlNode::Mapping { entries, .. } = node else {
                return;
            };
            let mut seen: HashMap<&str, Span> = HashMap::new();
            for (key, _) in entries {
                let Some(name) = key.as_scalar() else {
                    continue;
                };
                match seen.get(name) {
                    Some(first) => visit(name, key.span(), *first),
                    None => {
                        seen.insert(name, key.span());
                    }
                }
            }
        });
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

impl From<ScalarStyle> for ScalarKind {
    fn from(style: ScalarStyle) -> Self {
        match style {
            ScalarStyle::SingleQuoted => ScalarKind::SingleQuoted,
            ScalarStyle::DoubleQuoted => ScalarKind::DoubleQuoted,
            ScalarStyle::Literal => ScalarKind::Literal,
            ScalarStyle::Folded => ScalarKind::Folded,
            _ => ScalarKind::Plain,
        }
    }
}

enum Frame {
    Seq(Vec<YamlNode>, Option<String>, Span),
    Map(
        Vec<(YamlNode, YamlNode)>,
        Option<YamlNode>,
        Option<String>,
        Span,
    ),
}

/// The name of the anchor among the node properties (anchor and tag, in
/// either order) that start at byte `pos` of `text`. The parser reports
/// anchors only as numeric IDs, so the name is read back from the source.
fn anchor_name_at(text: &str, pos: usize) -> Option<String> {
    let mut rest = text.get(pos..)?;
    for _ in 0..2 {
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | '[' | ']' | '{' | '}'))
            .unwrap_or(rest.len());
        let token = &rest[..end];
        if let Some(name) = token.strip_prefix('&') {
            return (!name.is_empty()).then(|| name.to_owned());
        }
        if !token.starts_with('!') {
            return None;
        }
        rest = rest[end..].trim_start();
    }
    None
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
    // Anchor ID -> (name, text of the anchored scalar).
    let mut anchors: HashMap<usize, (String, Option<String>)> = HashMap::new();
    let anchor_name = |id: usize, start: usize| -> Option<String> {
        (id > 0)
            .then(|| anchor_name_at(text, start - base))
            .flatten()
    };

    let mut alias_text = 0usize;
    let failure = |message: &str, offset: usize, documents: usize| YamlDocument {
        root: None,
        error: Some(YamlError {
            message: message.to_owned(),
            span: Span::empty(offset),
        }),
        multiple_documents: documents > 1,
    };

    for item in Parser::new_from_str(text) {
        let (event, span) = match item {
            Ok(pair) => pair,
            Err(err) => {
                return failure(err.info(), to_offset(*err.marker()), documents);
            }
        };
        let span = Span::new(to_offset(span.start), to_offset(span.end));
        if matches!(event, Event::SequenceStart(..) | Event::MappingStart(..))
            && stack.len() >= MAX_DEPTH
        {
            let message = format!("nested more than {MAX_DEPTH} levels deep");
            return failure(&message, span.start, documents);
        }
        let completed = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                None
            }
            Event::Scalar(value, style, anchor_id, _) => {
                let kind = ScalarKind::from(style);
                let empty = span.is_empty() && kind == ScalarKind::Plain;
                let value = Cow::into_owned(value);
                let anchor = anchor_name(anchor_id, span.start);
                if anchor_id > 0 {
                    let text = (!empty).then(|| value.clone());
                    anchors.insert(anchor_id, (anchor.clone().unwrap_or_default(), text));
                }
                Some(YamlNode::Scalar {
                    value,
                    kind,
                    empty,
                    anchor,
                    span,
                })
            }
            Event::Alias(id) => {
                alias_text += anchors
                    .get(&id)
                    .and_then(|(_, value)| value.as_ref())
                    .map_or(0, String::len);
                if alias_text > MAX_ALIAS_TEXT {
                    return failure("aliases repeat too much text", span.start, documents);
                }
                let (name, value) = anchors.get(&id).cloned().unwrap_or_default();
                let name = if name.is_empty() {
                    text.get(span.start - base..span.end - base)
                        .unwrap_or_default()
                        .trim_start_matches('*')
                        .to_owned()
                } else {
                    name
                };
                Some(YamlNode::Alias { name, value, span })
            }
            Event::SequenceStart(anchor_id, _) => {
                let anchor = anchor_name(anchor_id, span.start);
                if anchor_id > 0 {
                    anchors.insert(anchor_id, (anchor.clone().unwrap_or_default(), None));
                }
                stack.push(Frame::Seq(Vec::new(), anchor, span));
                None
            }
            Event::MappingStart(anchor_id, _) => {
                let anchor = anchor_name(anchor_id, span.start);
                if anchor_id > 0 {
                    anchors.insert(anchor_id, (anchor.clone().unwrap_or_default(), None));
                }
                stack.push(Frame::Map(Vec::new(), None, anchor, span));
                None
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Frame::Seq(items, anchor, span)) => Some(YamlNode::Sequence {
                    items,
                    anchor,
                    span,
                }),
                _ => None,
            },
            Event::MappingEnd => match stack.pop() {
                Some(Frame::Map(entries, _, anchor, span)) => Some(YamlNode::Mapping {
                    entries,
                    anchor,
                    span,
                }),
                _ => None,
            },
            _ => None,
        };
        if let Some(node) = completed {
            match stack.last_mut() {
                Some(Frame::Seq(items, ..)) => items.push(node),
                Some(Frame::Map(entries, pending, ..)) => match pending.take() {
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

/// Where the scalars are in a text, see [`scalars`].
#[derive(Debug, PartialEq)]
pub(crate) struct Scalars {
    /// Kinds and locations in document order. The location of a quoted scalar
    /// includes whitespace and a comment after it.
    pub(crate) found: Vec<(ScalarKind, Span)>,
    /// The scalars after this offset are unknown because of a syntax error.
    pub(crate) known_to: usize,
}

/// Finds the scalars in `text`, whose first byte lies at absolute offset `base`.
///
/// In contrast to [`parse`], this includes scalars before a syntax error and in
/// further YAML documents, and the locations are also right after a lone
/// carriage return, which ends a line in YAML but not in a [`LineIndex`].
pub(crate) fn scalars(text: &str, base: usize) -> Scalars {
    // The markers count characters and never go back.
    let mut chars = text.char_indices().map(|(offset, _)| offset).enumerate();
    let mut last = (0, 0);
    let mut to_offset = |marker: Marker| {
        while last.0 < marker.index() {
            last = chars
                .find(|(index, _)| *index == marker.index())
                .unwrap_or((usize::MAX, text.len()));
        }
        base + last.1
    };
    let mut found = Vec::new();
    let mut known_to = base;
    let mut depth = 0;
    for item in Parser::new_from_str(text) {
        let Ok((event, span)) = item else {
            return Scalars { found, known_to };
        };
        match event {
            Event::Scalar(_, style, ..) => {
                let start = to_offset(span.start);
                known_to = to_offset(span.end);
                found.push((style.into(), Span::new(start, known_to)));
            }
            Event::SequenceStart(..) | Event::MappingStart(..) if depth == MAX_DEPTH => {
                return Scalars { found, known_to };
            }
            Event::SequenceStart(..) | Event::MappingStart(..) => depth += 1,
            Event::SequenceEnd | Event::MappingEnd => depth -= 1,
            _ => {}
        }
    }
    Scalars {
        found,
        known_to: base + text.len(),
    }
}

/// What `text` means, one parser event per item: every value with its kind, tag
/// and anchor, in all YAML documents. The last item is the syntax error, if any.
#[cfg(test)]
pub(crate) fn events(text: &str) -> Vec<String> {
    let mut events = Vec::new();
    for item in Parser::new_from_str(text) {
        match item {
            Ok((event, _)) => events.push(format!("{event:?}")),
            Err(error) => {
                // The parser would repeat it forever.
                events.push(format!("error {}", error.info()));
                break;
            }
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_scalars() {
        let text = "é: 'a'\r'b': \"é\"\nc: |+\n  d \n\n--- >\n e\n---\nf: \"g\"\nh: [\n";
        let Scalars { found, known_to } = scalars(text, 0);
        let found: Vec<_> = found
            .iter()
            .filter(|(kind, _)| *kind != ScalarKind::Plain)
            .map(|(kind, span)| (*kind, span.slice(text).expect("in the text")))
            .collect();
        assert_eq!(
            found,
            [
                (ScalarKind::SingleQuoted, "'a'"),
                (ScalarKind::SingleQuoted, "'b'"),
                (ScalarKind::DoubleQuoted, "\"é\""),
                (ScalarKind::Literal, "|+\n  d \n\n"),
                (ScalarKind::Folded, ">\n e\n"),
                (ScalarKind::DoubleQuoted, "\"g\""),
            ]
        );
        assert_eq!(text[known_to..], *": [\n");
        assert_eq!(scalars("a: b", 5).known_to, 9);
        let deep = scalars(&format!("- 'a'\n- {}", "[".repeat(100_000)), 0);
        assert_eq!((deep.found.len(), deep.known_to), (1, 5));
    }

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
    fn records_anchors_and_resolves_aliases() {
        let text = "options:\n  - &pg 'PostgreSQL'\n  - &mongo !!str MongoDB\n  - [&x a, *pg]\nchosen: *pg\nmap: &m\n  k: v\nref: *m\n";
        let doc = parse(text, 0);
        assert!(doc.error.is_none(), "{:?}", doc.error);
        let root = doc.root.expect("root");
        let Some(YamlNode::Sequence { items, .. }) = root.get("options") else {
            panic!("sequence expected");
        };
        assert_eq!(items[0].anchor(), Some("pg"));
        assert_eq!(items[1].anchor(), Some("mongo"));
        assert_eq!(items[1].as_scalar(), Some("MongoDB"));
        let YamlNode::Sequence { items: inner, .. } = &items[2] else {
            panic!("flow sequence expected");
        };
        assert_eq!(inner[0].anchor(), Some("x"));
        assert_eq!(inner[1].as_resolved_scalar(), Some("PostgreSQL"));
        let chosen = root.get("chosen").expect("chosen");
        assert!(matches!(chosen, YamlNode::Alias { name, .. } if name == "pg"));
        assert_eq!(chosen.as_resolved_scalar(), Some("PostgreSQL"));
        assert_eq!(chosen.as_scalar(), None);
        assert_eq!(root.get("map").and_then(YamlNode::anchor), Some("m"));
        let reference = root.get("ref").expect("ref");
        assert!(matches!(reference, YamlNode::Alias { name, value: None, .. } if name == "m"));
    }

    #[test]
    fn unknown_alias_is_a_syntax_error() {
        let doc = parse("a: *missing\n", 0);
        assert!(doc.error.is_some());
    }

    #[test]
    fn limits_nesting() {
        let nested = |depth: usize| parse(&format!("{}x\n", "- ".repeat(depth)), 0);
        assert!(nested(MAX_DEPTH).error.is_none());
        for text in [
            "- ".repeat(100_000),
            "? ".repeat(100_000),
            "[".repeat(100_000),
        ] {
            let doc = parse(&text, 0);
            assert!(doc.error.is_some() && doc.root.is_none());
        }
        let error = nested(MAX_DEPTH + 1).error.expect("error");
        assert!(error.message.contains("levels deep"));
        assert_eq!(error.span.start, 2 * MAX_DEPTH);
    }

    #[test]
    fn limits_text_repeated_by_aliases() {
        let list = |aliases: usize| {
            let text = "x".repeat(1024);
            parse(&format!("- &a {text}\n{}", "- *a\n".repeat(aliases)), 0)
        };
        assert!(list(1024).error.is_none());
        let error = list(1025).error.expect("error");
        assert!(error.message.contains("aliases"));
    }

    #[test]
    fn empty_input_has_no_root() {
        let doc = parse("", 0);
        assert!(doc.root.is_none());
        assert!(doc.error.is_none());
    }
}
