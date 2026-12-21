//! MG2xx: YAML front matter.
//!
//! YAML syntax (MG201), YAML style (MG202-MG205) and MADR metadata semantics
//! (MG206) are separate rules on purpose: a document can be valid YAML and
//! still violate style or MADR conventions.

pub(crate) mod duplicate_key;
pub(crate) mod empty_value;
pub(crate) mod front_matter_syntax;
pub(crate) mod line_length;
pub(crate) mod trailing_whitespace;
pub(crate) mod value_type;

use crate::formats::madr::frontmatter::FrontMatter;
use crate::formats::yaml::YamlNode;
use crate::rules::DocumentContext;
use crate::source::Span;

/// The front matter of a Markdown ADR, if present.
pub(super) fn front_matter<'a>(ctx: &DocumentContext<'a>) -> Option<&'a FrontMatter> {
    ctx.markdown()?.front_matter.as_ref()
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
    visit(node);
    match node {
        YamlNode::Sequence { items, .. } => {
            for item in items {
                walk(item, visit);
            }
        }
        YamlNode::Mapping { entries, .. } => {
            for (key, value) in entries {
                walk(key, visit);
                walk(value, visit);
            }
        }
        _ => {}
    }
}
