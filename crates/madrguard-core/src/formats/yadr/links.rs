//! Markdown links inside YADR string values.
//!
//! YADR values are rich text ("bold, italic, tables, hyperlinks"), so every
//! string value is read as Markdown with the MADR parser. The parsed value is
//! the YAML scalar after unquoting and folding, which differs from the source
//! text; each link is therefore located in the scalar's source by its written
//! form, then by its destination, and otherwise reported at the whole value.

use crate::formats::madr::links_in;
use crate::formats::yaml::YamlNode;
use crate::links::Link;
use crate::source::Span;

/// The links of all string values below `node` (mapping keys excluded;
/// aliases are skipped, their anchored value is scanned where it is
/// written), with absolute spans in `text`.
pub(super) fn extract(text: &str, node: &YamlNode) -> Vec<Link> {
    let mut links = Vec::new();
    visit(text, node, &mut links);
    links
}

fn visit(text: &str, node: &YamlNode, links: &mut Vec<Link>) {
    match node {
        YamlNode::Scalar {
            value,
            empty: false,
            span,
            ..
        } => scan(text, value, *span, links),
        YamlNode::Sequence { items, .. } => {
            for item in items {
                visit(text, item, links);
            }
        }
        YamlNode::Mapping { entries, .. } => {
            for (_, value) in entries {
                visit(text, value, links);
            }
        }
        _ => {}
    }
}

fn scan(text: &str, value: &str, span: Span, links: &mut Vec<Link>) {
    // Cheap pre-check: every Markdown link or autolink needs one of these.
    if !value.contains(['[', '<']) {
        return;
    }
    let raw = text.get(span.start..span.end).unwrap_or_default();
    let mut cursor = 0;
    for mut link in links_in(value) {
        let written = value
            .get(link.span.start..link.span.end)
            .unwrap_or_default();
        link.span =
            match find(raw, cursor, written).or_else(|| find(raw, cursor, &link.destination)) {
                Some((start, end)) => {
                    cursor = end;
                    Span::new(span.start + start, span.start + end)
                }
                None => span,
            };
        links.push(link);
    }
}

/// The range of the first occurrence of `needle` in `haystack` at or after
/// `from`.
fn find(haystack: &str, from: usize, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let start = from + haystack.get(from..)?.find(needle)?;
    Some((start, start + needle.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::yaml;
    use crate::links::LinkKind;

    fn links(text: &str) -> Vec<(LinkKind, String, String)> {
        let root = yaml::parse(text, 0).root.expect("root");
        extract(text, &root)
            .into_iter()
            .map(|l| {
                (
                    l.kind,
                    l.destination,
                    text[l.span.start..l.span.end].to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn links_in_plain_quoted_and_block_scalars() {
        let text = "title: '[A](a.md)'\nlist:\n  - see <https://example.org>\n  - &x \"![i](img/x.png)\"\nmore: |\n  Intro.\n\n  Details in [B](b.md#part) and [B](b.md#part).\n";
        assert_eq!(
            links(text),
            vec![
                (LinkKind::Link, "a.md".into(), "[A](a.md)".into()),
                (
                    LinkKind::Link,
                    "https://example.org".into(),
                    "<https://example.org>".into()
                ),
                (
                    LinkKind::Image,
                    "img/x.png".into(),
                    "![i](img/x.png)".into()
                ),
                (LinkKind::Link, "b.md#part".into(), "[B](b.md#part)".into()),
                (LinkKind::Link, "b.md#part".into(), "[B](b.md#part)".into()),
            ]
        );
        // Repeated links map to distinct positions.
        let root = yaml::parse(text, 0).root.expect("root");
        let found = extract(text, &root);
        assert_ne!(found[3].span, found[4].span);
    }

    #[test]
    fn folded_text_falls_back_to_the_destination() {
        // Folding joins the lines, so the written form spans a line break in
        // the source but not in the value.
        let text = "more: >\n  See [the\n  guide](docs/guide.md).\n";
        assert_eq!(
            links(text),
            vec![(
                LinkKind::Link,
                "docs/guide.md".into(),
                "docs/guide.md".into()
            )]
        );
    }

    #[test]
    fn keys_aliases_and_code_are_ignored() {
        let text = "'[k](k.md)': x\na: &v '[v](v.md)'\nb: *v\nc: '`[c](c.md)`'\nd: plain text\n";
        assert_eq!(
            links(text),
            vec![(LinkKind::Link, "v.md".into(), "[v](v.md)".into())]
        );
    }

    #[test]
    fn escapes_fall_back_to_the_destination() {
        let text = "a: \"[x\\u0041](y.md)\"\n";
        assert_eq!(
            links(text),
            vec![(LinkKind::Link, "y.md".into(), "y.md".into())]
        );
    }
}
