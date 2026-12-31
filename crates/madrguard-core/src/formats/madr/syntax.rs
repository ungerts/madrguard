//! Markdown-specific syntax information of a MADR document.
//!
//! These types describe *how* the document is written (heading levels, list
//! markers, link syntax). They are only consumed by Markdown-specific rules
//! and by MADR normalization; format-independent rules use
//! [`Adr`](crate::model::Adr) instead.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::Serialize;

use super::frontmatter::FrontMatter;
use super::sections::MadrSection;
use crate::source::Span;

/// Markdown structure extracted in a single pass over the document.
#[derive(Debug, Clone, Default)]
pub struct MarkdownSyntax {
    /// Parsed front matter, if present and terminated.
    pub front_matter: Option<FrontMatter>,
    /// Span of an opening `---` line that has no closing delimiter.
    pub unterminated_front_matter: Option<Span>,
    /// The Markdown body (everything after the front matter).
    pub body: Span,
    /// All headings in document order, including headings nested in block
    /// quotes or list items (see [`Heading::top_level`]).
    pub headings: Vec<Heading>,
    /// One section per top-level heading, in document order.
    pub sections: Vec<Section>,
    /// Top-level blocks other than headings, in document order.
    pub blocks: Vec<Block>,
    /// All list items at any depth, in document order.
    pub list_items: Vec<ListItem>,
    /// All links and images.
    pub links: Vec<Link>,
    /// Anchor names declared with HTML `id`/`name` attributes.
    pub html_anchors: Vec<String>,
    /// Spans of fenced and indented code blocks at any depth.
    pub code_blocks: Vec<Span>,
    /// Spans of hard line breaks (trailing double space or backslash).
    pub hard_breaks: Vec<Span>,
    /// Where the chosen option is stated in the Decision Outcome section.
    pub chosen_statement: Option<ChosenStatement>,
    /// The [`Self::anchors`], built when the first one is looked up.
    anchor_index: OnceLock<HashSet<String>>,
}

/// Markdown-specific placement of the chosen-option statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChosenStatement {
    /// The paragraph or list item containing the statement.
    pub span: Span,
    /// Span of the first content block or item of Decision Outcome.
    pub first_content: Span,
    /// Whether the statement opens the first content block of the section.
    pub leading: bool,
}

/// A heading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Heading {
    /// Level 1–6.
    pub level: u8,
    /// Plain text with inline formatting removed.
    pub text: String,
    /// Span of the whole heading (both lines for Setext headings).
    pub span: Span,
    /// GitHub-style anchor, unique within the document.
    pub anchor: String,
    /// Whether this is a Setext (underlined) heading.
    pub setext: bool,
    /// Whether the heading is a top-level block (not inside a quote or list).
    pub top_level: bool,
    /// The MADR template section this heading names, if any.
    pub known: Option<MadrSection>,
}

/// A document section: a top-level heading and the content up to the next
/// top-level heading of the same or a higher level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Index into [`MarkdownSyntax::headings`].
    pub heading: usize,
    /// Index of the enclosing section in [`MarkdownSyntax::sections`].
    pub parent: Option<usize>,
    /// Indices of directly nested sections.
    pub children: Vec<usize>,
    /// Indices into [`MarkdownSyntax::blocks`] of the direct content (before
    /// the first subsection).
    pub blocks: Vec<usize>,
    /// Heading start to section end, including subsections.
    pub span: Span,
}

/// Kind of a top-level block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockKind {
    /// A paragraph.
    Paragraph,
    /// A bullet or ordered list.
    List {
        /// Whether the list is ordered.
        ordered: bool,
    },
    /// A fenced or indented code block.
    Code,
    /// A block quote.
    BlockQuote,
    /// A table.
    Table,
    /// An HTML block with visible content.
    Html,
    /// An HTML block consisting only of comments (not content).
    HtmlComment,
    /// A thematic break (`---`).
    ThematicBreak,
    /// Anything else (footnote definitions, math, ...).
    Other,
}

/// A top-level block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Kind.
    pub kind: BlockKind,
    /// Location.
    pub span: Span,
    /// Plain text (code block content excluded).
    pub text: String,
    /// For lists: indices into [`MarkdownSyntax::list_items`] of its items.
    pub items: Vec<usize>,
}

impl Block {
    /// Whether the block counts as section content.
    #[must_use]
    pub fn is_content(&self) -> bool {
        self.kind != BlockKind::HtmlComment
    }
}

/// The marker of a list item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ListMarker {
    /// `*`, `-` or `+`.
    Bullet(char),
    /// `1.` or `1)`.
    Ordered,
    /// Not found in the text. No document is known for which this happens.
    Unknown,
}

/// A list item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// Location of the whole item.
    pub span: Span,
    /// Marker.
    pub marker: ListMarker,
    /// Location of the marker character(s); empty if the marker is unknown.
    pub marker_span: Span,
    /// Nesting depth; 1 for items of a top-level list.
    pub depth: usize,
    /// Number of the list that the item belongs to, in document order from 0.
    /// Items of one list are not necessarily adjacent in
    /// [`MarkdownSyntax::list_items`], because nested items are between them.
    pub list: usize,
    /// Plain text of the item itself, excluding nested lists.
    pub text: String,
}

pub use crate::links::{Link, LinkKind};

impl MarkdownSyntax {
    /// The first section whose heading names `kind`.
    #[must_use]
    pub fn section(&self, kind: MadrSection) -> Option<&Section> {
        self.sections
            .iter()
            .find(|s| self.headings[s.heading].known == Some(kind))
    }

    /// The heading of a section.
    #[must_use]
    pub fn heading_of(&self, section: &Section) -> &Heading {
        &self.headings[section.heading]
    }

    /// The direct content blocks of a section.
    pub fn blocks_of<'a>(&'a self, section: &'a Section) -> impl Iterator<Item = &'a Block> + 'a {
        section.blocks.iter().map(move |&i| &self.blocks[i])
    }

    /// Whether a section has neither content nor subsections. A level 1 heading
    /// is the title, which needs no content of its own and is never empty.
    pub(crate) fn is_empty_section(&self, section: &Section) -> bool {
        self.heading_of(section).level > 1
            && section.children.is_empty()
            && !self.blocks_of(section).any(Block::is_content)
    }

    /// Top-level level-1 headings (titles) in order.
    pub fn titles(&self) -> impl Iterator<Item = &Heading> {
        self.headings.iter().filter(|h| h.top_level && h.level == 1)
    }

    /// Whether `offset` lies inside a code block.
    #[must_use]
    pub fn in_code_block(&self, offset: usize) -> bool {
        self.code_blocks.iter().any(|span| span.contains(offset))
    }

    /// All anchors that a `#fragment` link may target.
    pub fn anchors(&self) -> impl Iterator<Item = &str> {
        self.headings
            .iter()
            .map(|h| h.anchor.as_str())
            .chain(self.html_anchors.iter().map(String::as_str))
    }

    /// Whether `anchor` is one of the [`Self::anchors`]. The document must be
    /// parsed completely.
    pub(crate) fn has_anchor(&self, anchor: &str) -> bool {
        self.anchor_index
            .get_or_init(|| self.anchors().map(str::to_owned).collect())
            .contains(anchor)
    }
}
