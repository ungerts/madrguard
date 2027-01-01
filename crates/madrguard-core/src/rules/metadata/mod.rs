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
use crate::rules::{DocumentContext, Sink};
use crate::source::{RelPath, Span};

/// The front matter of a Markdown ADR. Without one, records that there is
/// nothing to judge, or a skipped check if its end is unknown.
pub(super) fn front_matter<'a>(
    ctx: &DocumentContext<'a>,
    sink: &mut Sink,
) -> Option<&'a FrontMatter> {
    let md = ctx.markdown()?;
    if md.unterminated_front_matter.is_some() {
        skip_unreadable(ctx.path(), sink);
    } else if md.front_matter.is_none() {
        sink.not_applicable();
    }
    md.front_matter.as_ref()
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

/// Records that metadata could not be judged because it cannot be read.
pub(super) fn skip_unreadable(path: &RelPath, sink: &mut Sink) {
    sink.skip(path.clone(), None, "the metadata could not be read");
}

/// The successfully parsed root node of the front matter. Without one, records
/// a skipped check if the YAML is invalid, otherwise that there is nothing to
/// judge.
pub(super) fn root<'a>(ctx: &DocumentContext<'a>, sink: &mut Sink) -> Option<&'a YamlNode> {
    let yaml = &front_matter(ctx, sink)?.yaml;
    if yaml.root.is_none() {
        if yaml.error.is_some() {
            skip_unreadable(ctx.path(), sink);
        } else {
            sink.not_applicable();
        }
    }
    yaml.root.as_ref()
}

/// Records that there is nothing to judge if no mapping in a YAML tree has a
/// key.
pub(super) fn needs_a_key(root: &YamlNode, sink: &mut Sink) {
    sink.not_applicable(); // Unless there is a key.
    walk(root, &mut |node| {
        if matches!(node, YamlNode::Mapping { entries, .. } if !entries.is_empty()) {
            sink.performed();
        }
    });
}

/// Spans of the front matter content lines, without line terminators. Records
/// that there is nothing to judge if there are none.
pub(super) fn lines(text: &str, content: Span, sink: &mut Sink) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut start = content.start;
    let slice = &text[content.start..content.end];
    for line in slice.split_inclusive('\n') {
        let body = line.trim_end_matches('\n').trim_end_matches('\r');
        spans.push(Span::new(start, start + body.len()));
        start += line.len();
    }
    if spans.is_empty() {
        sink.not_applicable();
    }
    spans
}

/// Visits every node of a YAML tree.
pub(super) fn walk<'a>(node: &'a YamlNode, visit: &mut dyn FnMut(&'a YamlNode)) {
    node.walk(visit);
}
