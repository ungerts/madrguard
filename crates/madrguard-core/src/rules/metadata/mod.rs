//! MG2xx: YAML front matter.
//!
//! YAML syntax (MG201), YAML style (MG202-MG205) and metadata semantics
//! (MG206) are separate rules on purpose: a document can be valid YAML and
//! still violate style or MADR conventions. In YADR, MG206 only checks the
//! fields that madrguard adds. `review-due` (MG207) reads the
//! normalized metadata and therefore works for every format. The policy rules
//! (MG208, MG209) check the fields configured in `metadata.fields`; they read
//! the YAML of either format, because the model only has the known fields.

pub(crate) mod duplicate_key;
pub(crate) mod empty_value;
pub(crate) mod front_matter_syntax;
pub(crate) mod line_length;
pub(crate) mod missing_required;
pub(crate) mod policy_violation;
pub(crate) mod review_due;
pub(crate) mod trailing_whitespace;
pub(crate) mod value_type;

use crate::formats::madr::frontmatter::FrontMatter;
use crate::formats::yaml::YamlNode;
use crate::rules::DocumentContext;
use crate::source::{RelPath, Span};

/// The front matter of a Markdown ADR, if present.
pub(super) fn front_matter<'a>(ctx: &DocumentContext<'a>) -> Option<&'a FrontMatter> {
    ctx.markdown()?.front_matter.as_ref()
}

/// The metadata mapping of a document in either format.
pub(super) enum MetadataBlock<'a> {
    /// The mapping, or `None` if the document has no metadata, and the place
    /// where a missing field is reported.
    Known(Option<&'a YamlNode>, Span),
    /// Metadata that cannot be read; other rules report why.
    Unreadable,
}

/// Finds the metadata: the front matter of a Markdown ADR or the `metadata`
/// mapping of a YADR document.
pub(super) fn metadata_block<'a>(ctx: &DocumentContext<'a>) -> MetadataBlock<'a> {
    let node = if let Some(md) = ctx.markdown() {
        match &md.front_matter {
            None if md.unterminated_front_matter.is_some() => return MetadataBlock::Unreadable,
            None => None,
            Some(fm) if fm.yaml.error.is_some() => return MetadataBlock::Unreadable,
            Some(fm) => match &fm.yaml.root {
                None => return MetadataBlock::Known(None, Span::empty(fm.span.start)),
                root => root.as_ref(),
            },
        }
    } else {
        match ctx.yadr().and_then(|y| y.root()) {
            None => return MetadataBlock::Unreadable,
            Some(root) => root.get("metadata"),
        }
    };
    match node {
        Some(map @ YamlNode::Mapping { span, .. }) => {
            MetadataBlock::Known(Some(map), Span::empty(span.start))
        }
        Some(node) if !node.is_null() => MetadataBlock::Unreadable,
        _ => MetadataBlock::Known(None, ctx.start_span()),
    }
}

/// Whether a field counts as absent: null, an empty text or an empty list.
pub(super) fn is_blank(node: &YamlNode) -> bool {
    match node {
        YamlNode::Sequence { items, .. } => items.iter().all(is_blank),
        YamlNode::Mapping { .. } | YamlNode::Alias { .. } => false,
        YamlNode::Scalar { value, .. } => node.is_null() || value.trim().is_empty(),
    }
}

/// Formats texts as `` `a`, `b` ``.
pub(super) fn code_list(values: &[String]) -> String {
    values
        .iter()
        .map(|v| format!("`{v}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Records that the policies could not be checked on an unreadable document.
pub(super) fn skip_unreadable(path: &RelPath, sink: &mut crate::rules::Sink) {
    sink.skip(path.clone(), None, "the metadata could not be read");
}

/// The successfully parsed root node of the front matter.
pub(super) fn root<'a>(ctx: &DocumentContext<'a>) -> Option<&'a YamlNode> {
    front_matter(ctx)?.yaml.root.as_ref()
}

/// Spans of the front matter content lines, without line terminators.
pub(super) fn lines(text: &str, content: Span) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut start = content.start;
    let slice = &text[content.start..content.end];
    for line in slice.split_inclusive('\n') {
        let body = line.trim_end_matches('\n').trim_end_matches('\r');
        spans.push(Span::new(start, start + body.len()));
        start += line.len();
    }
    spans
}

/// Visits every node of a YAML tree.
pub(super) fn walk<'a>(node: &'a YamlNode, visit: &mut dyn FnMut(&'a YamlNode)) {
    node.walk(visit);
}
