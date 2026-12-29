//! What a MADR document means, for tests that compare it before and after a
//! change of the text.

use std::fmt::Write as _;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::parser::OPTIONS;
use crate::source::{RelPath, SourceDocument};

/// How precisely [`structure`] describes lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lists {
    /// Completely.
    Exact,
    /// Without what changes if adjacent bullet lists are joined or a list is
    /// split: where a list begins and ends, and whether it is loose, that is,
    /// whether the texts of its items are paragraphs.
    Joined,
}

/// The front matter and the sequence of block and inline elements with their
/// texts, one per line.
///
/// Not part of it, because they do not change what a reader sees: how an
/// element is written (such as the marker of an item), whitespace at line ends
/// in HTML and in the titles of links, and the width of whitespace in code spans.
pub(crate) fn structure(text: &str, lists: Lists) -> String {
    let path = RelPath::new("0001-x.md").expect("path");
    let parsed = super::parse(&SourceDocument::new(path, text));
    let body = parsed.markdown().expect("Markdown").body;
    let mut out = format!("front matter {:?}\n", &text[..body.start]);

    let parser = Parser::new_ext(&text[body.start..], OPTIONS);
    let mut definitions: Vec<String> = parser
        .reference_definitions()
        .iter()
        .map(|(label, link)| {
            let title = link.title.as_deref().map(words);
            format!("definition {:?} {:?} {title:?}\n", words(label), link.dest)
        })
        .collect();
    definitions.sort();
    out.extend(definitions);

    // Text and HTML can arrive in any number of parts.
    let mut run = String::new();
    let mut run_is_html = false;
    let mut in_paragraph = false;
    let mut in_html = false;
    let mut item_depth = 0;
    for event in parser {
        let event = match event {
            Event::Text(part) if !in_html => {
                paragraph(&mut out, &mut in_paragraph, lists);
                run.push_str(&part);
                continue;
            }
            // Indentation of an HTML block arrives as text.
            Event::Html(part) | Event::Text(part) => {
                if !run_is_html {
                    flush(&mut out, &mut run, false, true);
                }
                run_is_html = true;
                run.push_str(&part);
                continue;
            }
            event => event,
        };
        let at_line_end = match &event {
            Event::Start(tag) => !is_inline(&tag.to_end()),
            Event::End(tag) => !is_inline(tag),
            Event::SoftBreak | Event::HardBreak | Event::Rule => true,
            _ => false,
        };
        flush(&mut out, &mut run, run_is_html, at_line_end);
        run_is_html = false;
        match &event {
            Event::Start(Tag::HtmlBlock) => in_html = true,
            Event::End(TagEnd::HtmlBlock) => in_html = false,
            Event::Start(Tag::Item) => item_depth += 1,
            Event::End(TagEnd::Item) => item_depth -= 1,
            _ => {}
        }
        let block = match &event {
            Event::Start(tag) => !is_inline(&tag.to_end()),
            Event::End(tag) => !is_inline(tag),
            Event::Rule | Event::TaskListMarker(_) => true,
            _ => false,
        };
        if block {
            in_paragraph = false;
        } else {
            paragraph(&mut out, &mut in_paragraph, lists);
        }
        if lists == Lists::Joined {
            match &event {
                Event::Start(Tag::List(None)) | Event::End(TagEnd::List(false)) => continue,
                Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) => continue,
                _ => {}
            }
        }
        let _ = match event {
            Event::Code(code) => writeln!(out, "code {:?}", words(&code)),
            Event::InlineHtml(html) => writeln!(out, "inline HTML {:?}", words(&html)),
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) => writeln!(out, "link {dest_url:?} {:?}", words(&title)),
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => writeln!(out, "image {dest_url:?} {:?}", words(&title)),
            event => writeln!(out, "{event:?}"),
        };
    }
    flush(&mut out, &mut run, run_is_html, true);
    assert_eq!(item_depth, 0);
    out
}

/// Marks the beginning of a paragraph, also of one in a tight list, for which
/// the parser reports none.
fn paragraph(out: &mut String, in_paragraph: &mut bool, lists: Lists) {
    if lists == Lists::Joined && !*in_paragraph {
        out.push_str("text block\n");
        *in_paragraph = true;
    }
}

fn is_inline(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

fn flush(out: &mut String, run: &mut String, html: bool, at_line_end: bool) {
    if !run.is_empty() {
        let _ = if html {
            let run = run.replace('\r', "");
            let lines: Vec<&str> = run.lines().map(str::trim_end).collect();
            writeln!(out, "HTML {:?}", lines.join("\n").trim_end())
        } else {
            let text = if at_line_end {
                run.trim_end_matches([' ', '\t'])
            } else {
                run.as_str()
            };
            if text.is_empty() {
                Ok(())
            } else {
                writeln!(out, "text {text:?}")
            }
        };
        run.clear();
    }
}

/// `text` with every run of whitespace replaced by one space.
fn words(text: impl AsRef<str>) -> String {
    text.as_ref()
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
