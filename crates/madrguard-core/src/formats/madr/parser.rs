//! Single-pass extraction of Markdown syntax using `pulldown-cmark`.

use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use super::sections::MadrSection;
use super::slug::Slugger;
use super::syntax::{
    Block, BlockKind, Heading, Link, LinkKind, ListItem, ListMarker, MarkdownSyntax, Section,
};
use crate::source::Span;

struct HeadingAcc {
    level: u8,
    span: Span,
    text: String,
    top_level: bool,
}

/// Number of enclosing links and images that receive a text. Images can be
/// nested without limit, and storing a text for each level would take quadratic
/// memory.
const MAX_NESTED_LINKS: usize = 16;

struct LinkAcc {
    index: usize,
    depth: usize,
}

/// The syntax extensions of GitHub that MADR documents use.
pub(super) const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES);

/// Parses the Markdown body `text[body.start..body.end]` and fills the
/// structural fields of `syntax`. All spans are absolute offsets in `text`.
pub(crate) fn parse_body(text: &str, body: Span, syntax: &mut MarkdownSyntax) {
    let source = &text[body.start..body.end];
    let base = body.start;
    let mut stack: Vec<Tag<'_>> = Vec::new();
    // The lists on the stack; searching the stack for every item would take
    // quadratic time in deeply nested lists.
    let mut open_lists: Vec<usize> = Vec::new();
    let mut list_count = 0;
    let mut current_block: Option<usize> = None;
    let mut heading: Option<HeadingAcc> = None;
    let mut items: Vec<usize> = Vec::new();
    let mut links: Vec<LinkAcc> = Vec::new();
    let mut slugger = Slugger::default();

    for (event, range) in Parser::new_ext(source, OPTIONS).into_offset_iter() {
        let span = trim_line_end(text, Span::new(range.start + base, range.end + base));
        match event {
            Event::Start(tag) => {
                if stack.is_empty() && !matches!(tag, Tag::Heading { .. }) {
                    syntax.blocks.push(Block {
                        kind: block_kind(&tag),
                        span,
                        text: String::new(),
                        items: Vec::new(),
                    });
                    current_block = Some(syntax.blocks.len() - 1);
                }
                match &tag {
                    Tag::Heading { level, .. } => {
                        heading = Some(HeadingAcc {
                            level: heading_level(*level),
                            span,
                            text: String::new(),
                            top_level: stack.is_empty(),
                        });
                    }
                    Tag::Item => {
                        let depth = open_lists.len();
                        let ordered = matches!(stack.last(), Some(Tag::List(Some(_))));
                        let (span, marker, marker_span) = locate_item(text, span, ordered);
                        syntax.list_items.push(ListItem {
                            span,
                            marker,
                            marker_span,
                            depth,
                            list: open_lists.last().copied().unwrap_or_default(),
                            text: String::new(),
                        });
                        let index = syntax.list_items.len() - 1;
                        if let Some(block) = current_block.map(|b| &mut syntax.blocks[b]) {
                            if depth == 1 {
                                block.items.push(index);
                            }
                            if !block.text.is_empty() {
                                block.text.push('\n');
                            }
                        }
                        items.push(index);
                    }
                    Tag::Paragraph => {
                        if let Some(&item) = items.last() {
                            let item_text = &mut syntax.list_items[item].text;
                            if !item_text.is_empty() {
                                item_text.push(' ');
                            }
                        }
                    }
                    Tag::Link {
                        link_type,
                        dest_url,
                        ..
                    }
                    | Tag::Image {
                        link_type,
                        dest_url,
                        ..
                    } => {
                        syntax.links.push(Link {
                            kind: if matches!(tag, Tag::Image { .. }) {
                                LinkKind::Image
                            } else {
                                LinkKind::Link
                            },
                            destination: dest_url.to_string(),
                            text: String::new(),
                            span,
                            reference_style: matches!(
                                link_type,
                                LinkType::Reference
                                    | LinkType::Collapsed
                                    | LinkType::Shortcut
                                    | LinkType::ReferenceUnknown
                                    | LinkType::CollapsedUnknown
                                    | LinkType::ShortcutUnknown
                            ),
                        });
                        links.push(LinkAcc {
                            index: syntax.links.len() - 1,
                            depth: stack.len(),
                        });
                    }
                    Tag::CodeBlock(_) => syntax.code_blocks.push(span),
                    Tag::List(_) => {
                        open_lists.push(list_count);
                        list_count += 1;
                    }
                    _ => {}
                }
                stack.push(tag);
            }
            Event::End(end) => {
                if matches!(stack.pop(), Some(Tag::List(_))) {
                    open_lists.pop();
                }
                match end {
                    TagEnd::Heading(_) => {
                        if let Some(acc) = heading.take() {
                            let text = acc.text.trim().to_owned();
                            let anchor = slugger.slug(&text);
                            let setext = !source[acc.span.start - base..].starts_with('#');
                            syntax.headings.push(Heading {
                                level: acc.level,
                                known: if acc.top_level {
                                    MadrSection::from_heading(&text)
                                } else {
                                    None
                                },
                                text,
                                span: acc.span,
                                anchor,
                                setext,
                                top_level: acc.top_level,
                            });
                        }
                    }
                    TagEnd::Item => {
                        if let Some(item) = items.pop() {
                            let trimmed = syntax.list_items[item].text.trim().to_owned();
                            syntax.list_items[item].text = trimmed;
                        }
                    }
                    TagEnd::Link | TagEnd::Image => {
                        if links.last().is_some_and(|l| l.depth == stack.len()) {
                            links.pop();
                        }
                    }
                    TagEnd::Paragraph => {
                        if items.is_empty()
                            && let Some(block) = current_block.map(|b| &mut syntax.blocks[b])
                            && !block.text.is_empty()
                        {
                            block.text.push('\n');
                        }
                    }
                    TagEnd::HtmlBlock => {
                        if stack.is_empty()
                            && let Some(block) = current_block.map(|b| &mut syntax.blocks[b])
                            && is_comment_only(block.span.slice(text).unwrap_or(""))
                        {
                            block.kind = BlockKind::HtmlComment;
                        }
                    }
                    _ => {}
                }
                if stack.is_empty()
                    && let Some(block) = current_block.take().map(|b| &mut syntax.blocks[b])
                {
                    let trimmed = block.text.trim().to_owned();
                    block.text = trimmed;
                }
            }
            Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                // Code blocks contain nothing but text, so only the innermost
                // element can be one.
                if matches!(stack.last(), Some(Tag::CodeBlock(_))) {
                    continue;
                }
                push_text(syntax, &mut heading, &items, current_block, &links, &t);
            }
            Event::SoftBreak | Event::HardBreak => {
                if matches!(event, Event::HardBreak) {
                    syntax.hard_breaks.push(span);
                }
                push_text(syntax, &mut heading, &items, current_block, &links, " ");
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                collect_html_anchors(&html, &mut syntax.html_anchors);
            }
            Event::Rule if stack.is_empty() => {
                syntax.blocks.push(Block {
                    kind: BlockKind::ThematicBreak,
                    span,
                    text: String::new(),
                    items: Vec::new(),
                });
            }
            _ => {}
        }
    }

    build_sections(syntax, body);
}

fn push_text(
    syntax: &mut MarkdownSyntax,
    heading: &mut Option<HeadingAcc>,
    items: &[usize],
    current_block: Option<usize>,
    links: &[LinkAcc],
    text: &str,
) {
    for link in links.iter().rev().take(MAX_NESTED_LINKS) {
        syntax.links[link.index].text.push_str(text);
    }
    if let Some(acc) = heading {
        acc.text.push_str(text);
        return;
    }
    if let Some(&item) = items.last() {
        syntax.list_items[item].text.push_str(text);
    }
    if let Some(block) = current_block {
        syntax.blocks[block].text.push_str(text);
    }
}

/// Excludes trailing line terminators, which `pulldown-cmark` includes in
/// block ranges, so that spans end on the line where the content ends.
fn trim_line_end(text: &str, span: Span) -> Span {
    let bytes = text.as_bytes();
    let mut end = span.end;
    while end > span.start && matches!(bytes.get(end - 1), Some(b'\n' | b'\r')) {
        end -= 1;
    }
    Span::new(span.start, end)
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn block_kind(tag: &Tag<'_>) -> BlockKind {
    match tag {
        Tag::Paragraph => BlockKind::Paragraph,
        Tag::List(start) => BlockKind::List {
            ordered: start.is_some(),
        },
        Tag::CodeBlock(_) => BlockKind::Code,
        Tag::BlockQuote(_) => BlockKind::BlockQuote,
        Tag::Table(_) => BlockKind::Table,
        Tag::HtmlBlock => BlockKind::Html,
        _ => BlockKind::Other,
    }
}

/// Finds the marker of an item. Returns the span of the item, the marker and its
/// span.
///
/// `pulldown-cmark` begins an item at the offset of its marker minus the *width*
/// of the indentation, at most three columns. After a tab, this is too early,
/// because a tab is one byte but up to four columns wide: the span then begins at
/// the line ending or the `>` before the tab. Only blanks and these characters
/// can thus precede the marker, and the first other character is the marker.
fn locate_item(text: &str, item: Span, ordered: bool) -> (Span, ListMarker, Span) {
    const MAX_INDENT: usize = 3;
    let slice = item.slice(text).unwrap_or("");
    let content = slice.trim_start_matches([' ', '\t', '>', '\r', '\n']);
    let before = &slice[..slice.len() - content.len()];
    let (marker, len) = match content.bytes().next() {
        Some(c @ (b'*' | b'-' | b'+')) if !ordered => (ListMarker::Bullet(c.into()), 1),
        Some(b'0'..=b'9') if ordered => {
            let digits = content.bytes().take_while(u8::is_ascii_digit).count();
            (ListMarker::Ordered, digits + 1)
        }
        _ => (ListMarker::Unknown, 0),
    };
    if len == 0 || before.len() > MAX_INDENT {
        return (item, ListMarker::Unknown, Span::empty(item.start));
    }
    let indent = before.rfind(['>', '\r', '\n']).map_or(0, |i| i + 1);
    let start = item.start + before.len();
    let item = Span::new(item.start + indent, item.end);
    (item, marker, Span::new(start, start + len))
}

/// Whether an HTML block contains nothing but comments and whitespace.
fn is_comment_only(html: &str) -> bool {
    let mut rest = html.trim();
    while let Some(after) = rest.strip_prefix("<!--") {
        match after.find("-->") {
            Some(end) => rest = after[end + 3..].trim_start(),
            None => return true,
        }
    }
    rest.is_empty()
}

/// Collects `id="..."` and `name="..."` attribute values from an HTML fragment.
fn collect_html_anchors(html: &str, anchors: &mut Vec<String>) {
    let lower = html.to_ascii_lowercase();
    for attr in ["id", "name"] {
        let mut search = 0;
        while let Some(found) = lower[search..].find(attr) {
            let pos = search + found;
            search = pos + attr.len();
            let preceded_ok = pos > 0 && lower.as_bytes()[pos - 1].is_ascii_whitespace();
            let rest = lower[search..].trim_start();
            if !preceded_ok || !rest.starts_with('=') {
                continue;
            }
            let value_start = html.len() - rest.len() + 1;
            let value = html[value_start..].trim_start();
            let quote = value.chars().next();
            let parsed = match quote {
                Some(q @ ('"' | '\'')) => value[1..].split(q).next(),
                _ => value.split(|c: char| c.is_whitespace() || c == '>').next(),
            };
            if let Some(v) = parsed.filter(|v| !v.is_empty()) {
                anchors.push(v.to_owned());
            }
        }
    }
}

fn build_sections(syntax: &mut MarkdownSyntax, body: Span) {
    let top: Vec<usize> = syntax
        .headings
        .iter()
        .enumerate()
        .filter(|(_, h)| h.top_level)
        .map(|(i, _)| i)
        .collect();

    let mut open: Vec<usize> = Vec::new();
    for (section_index, &heading_index) in top.iter().enumerate() {
        let level = syntax.headings[heading_index].level;
        while open
            .last()
            .is_some_and(|&s| syntax.headings[syntax.sections[s].heading].level >= level)
        {
            open.pop();
        }
        let parent = open.last().copied();
        let end = top[section_index + 1..]
            .iter()
            .find(|&&h| syntax.headings[h].level <= level)
            .map_or(body.end, |&h| syntax.headings[h].span.start);
        syntax.sections.push(Section {
            heading: heading_index,
            parent,
            children: Vec::new(),
            blocks: Vec::new(),
            span: Span::new(syntax.headings[heading_index].span.start, end),
        });
        if let Some(p) = parent {
            syntax.sections[p].children.push(section_index);
        }
        open.push(section_index);
    }

    // Assign each block to the closest preceding top-level heading.
    let mut section = None::<usize>;
    let mut next = 0;
    for (block_index, block) in syntax.blocks.iter().enumerate() {
        while next < top.len() && syntax.headings[top[next]].span.start < block.span.start {
            section = Some(next);
            next += 1;
        }
        if let Some(s) = section {
            syntax.sections[s].blocks.push(block_index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> MarkdownSyntax {
        let mut syntax = MarkdownSyntax::default();
        parse_body(text, Span::new(0, text.len()), &mut syntax);
        syntax
    }

    #[test]
    fn items_know_their_list() {
        let s = parse("- a\n  1. b\n- c\n+ d\n\ne\n\n+ f\n");
        let lists: Vec<_> = s.list_items.iter().map(|i| (i.list, i.depth)).collect();
        assert_eq!(lists, [(0, 1), (1, 2), (0, 1), (2, 1), (3, 1)]);
    }

    #[test]
    fn atx_and_setext_headings() {
        let md = "Title\n=====\n\n## Context\n\nText\n\nSub\n---\n";
        let s = parse(md);
        assert_eq!(s.headings.len(), 3);
        assert!(s.headings[0].setext);
        assert_eq!(s.headings[0].level, 1);
        assert_eq!(s.headings[1].known, Some(MadrSection::Context));
        assert!(!s.headings[1].setext);
        assert_eq!(s.headings[2].level, 2);
        assert_eq!(s.sections.len(), 3);
    }

    #[test]
    fn headings_in_code_blocks_are_ignored() {
        let md = "# T\n\n```markdown\n# Not a heading\n## Context\n```\n";
        let s = parse(md);
        assert_eq!(s.headings.len(), 1);
        assert_eq!(s.blocks.len(), 1);
        assert_eq!(s.blocks[0].kind, BlockKind::Code);
        assert!(s.blocks[0].text.is_empty());
    }

    #[test]
    fn section_tree_and_blocks() {
        let md = "# T\n\n## Decision Outcome\n\nChosen.\n\n### Consequences\n\n* Good\n\n## More Information\n\nx\n";
        let s = parse(md);
        let outcome = s.section(MadrSection::DecisionOutcome).expect("outcome");
        assert_eq!(outcome.blocks.len(), 1);
        assert_eq!(outcome.children.len(), 1);
        let cons = &s.sections[outcome.children[0]];
        assert_eq!(cons.parent, Some(1));
        assert_eq!(
            s.blocks[cons.blocks[0]].kind,
            BlockKind::List { ordered: false }
        );
        assert_eq!(s.sections[0].children, vec![1, 3]);
    }

    #[test]
    fn inline_formatting_is_flattened() {
        let s = parse("## *Decision* `Outcome`\n\n**Chosen option:** \"X\", because y\n");
        assert_eq!(s.headings[0].text, "Decision Outcome");
        assert_eq!(s.headings[0].known, Some(MadrSection::DecisionOutcome));
        assert_eq!(s.blocks[0].text, "Chosen option: \"X\", because y");
    }

    #[test]
    fn deeply_nested_input_stays_cheap() {
        let s = parse(&format!("# T\n\n{}x\n", "* ".repeat(20_000)));
        assert_eq!(s.list_items.last().map(|i| i.depth), Some(20_000));

        let depth = 20_000;
        let s = parse(&format!(
            "# T\n\n{}{}\n",
            "![a".repeat(depth),
            "](x.png)".repeat(depth)
        ));
        let stored: usize = s.links.iter().map(|l| l.text.len()).sum();
        assert!(stored <= depth * MAX_NESTED_LINKS, "{stored}");
    }

    #[test]
    fn list_items_with_markers_and_depth() {
        let md = "* a\n  - b\n+ c\n\n1. one\n";
        let s = parse(md);
        let markers: Vec<_> = s.list_items.iter().map(|i| (i.marker, i.depth)).collect();
        assert_eq!(
            markers,
            vec![
                (ListMarker::Bullet('*'), 1),
                (ListMarker::Bullet('-'), 2),
                (ListMarker::Bullet('+'), 1),
                (ListMarker::Ordered, 1),
            ]
        );
        assert_eq!(s.list_items[0].text, "a");
        assert_eq!(
            &md[s.list_items[1].marker_span.start..s.list_items[1].marker_span.end],
            "-"
        );
    }

    #[test]
    fn links_images_and_references() {
        let md = "See [a](b.md#x), ![img](i.png) and [ref][r].\n\n[r]: <path with spaces.md>\n";
        let s = parse(md);
        let dests: Vec<_> = s
            .links
            .iter()
            .map(|l| (l.kind, l.destination.as_str(), l.reference_style))
            .collect();
        assert_eq!(
            dests,
            vec![
                (LinkKind::Link, "b.md#x", false),
                (LinkKind::Image, "i.png", false),
                (LinkKind::Link, "path with spaces.md", true),
            ]
        );
        assert_eq!(s.links[0].text, "a");
    }

    #[test]
    fn html_comments_are_not_content() {
        let s = parse("## Decision Drivers\n\n<!-- optional -->\n\n## Next\n");
        assert_eq!(s.blocks[0].kind, BlockKind::HtmlComment);
        assert!(!s.blocks[0].is_content());
    }

    #[test]
    fn html_anchor_attributes() {
        let s = parse("<a name=\"madr01\"></a>\n\nText <span id='x'>y</span>\n");
        assert_eq!(s.html_anchors, vec!["madr01".to_owned(), "x".to_owned()]);
    }

    #[test]
    fn crlf_offsets() {
        let md = "# T\r\n\r\n## Context\r\n\r\nText\r\n";
        let s = parse(md);
        assert_eq!(
            &md[s.headings[1].span.start..s.headings[1].span.start + 2],
            "##"
        );
        assert_eq!(s.blocks[0].text, "Text");
    }

    #[test]
    fn duplicate_heading_anchors() {
        let s = parse("## Option\n\n## Option\n");
        assert_eq!(s.headings[1].anchor, "option-1");
    }
}
