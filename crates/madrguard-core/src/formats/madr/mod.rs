//! Markdown Architectural Decision Records (MADR).
//!
//! Parsing happens once per document: front matter is split off and parsed
//! as YAML, the body is parsed with `pulldown-cmark` into [`MarkdownSyntax`],
//! and the syntax is normalized into an [`Adr`](crate::model::Adr).

pub mod frontmatter;
mod normalization;
mod parser;
pub mod sections;
pub mod slug;
#[cfg(test)]
pub(crate) mod structure;
pub mod syntax;

pub use sections::MadrSection;
pub use syntax::{Block, Heading, Link, ListItem, ListMarker, MarkdownSyntax};

use frontmatter::FrontMatterScan;

use super::{FormatSyntax, InputFormat, ParsedDocument};
use crate::source::{SourceDocument, Span};

/// The links and images of a Markdown text, with spans relative to `text`.
/// Used for Markdown inside other formats, such as YADR string values.
pub(crate) fn links_in(text: &str) -> Vec<Link> {
    let mut syntax = MarkdownSyntax::default();
    parser::parse_body(text, Span::new(0, text.len()), &mut syntax);
    syntax.links
}

/// Parses a MADR document.
#[must_use]
pub fn parse(document: &SourceDocument) -> ParsedDocument {
    let text = document.text();
    let mut syntax = MarkdownSyntax::default();
    let body_start = match frontmatter::scan(text) {
        FrontMatterScan::Absent => usize::from(text.starts_with('\u{feff}')) * 3,
        FrontMatterScan::Present {
            front_matter,
            body_start,
        } => {
            syntax.front_matter = Some(front_matter);
            body_start
        }
        FrontMatterScan::Unterminated { opening } => {
            syntax.unterminated_front_matter = Some(opening);
            usize::from(text.starts_with('\u{feff}')) * 3
        }
    };
    syntax.body = Span::new(body_start, text.len());
    parser::parse_body(text, syntax.body, &mut syntax);
    let adr = normalization::normalize(document, &mut syntax);
    ParsedDocument {
        format: InputFormat::Madr,
        adr,
        syntax: FormatSyntax::Markdown(Box::new(syntax)),
        complete: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ConsequenceKind;
    use crate::source::RelPath;

    const SAMPLE: &str = "---\nstatus: accepted\ndate: 2024-05-01\ndecision-makers: [Alice, Bob]\n---\n\n# Use PostgreSQL\n\n## Context and Problem Statement\n\nOrders must survive restarts.\n\n## Considered Options\n\n* \"PostgreSQL\"\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it.\n\n### Consequences\n\n* Good, because no training\n* Bad, because licensing review\n\n## More Information\n\nSee [ADR 2](0002-other.md) and <https://example.org>.\n";

    fn parse_sample(text: &str) -> ParsedDocument {
        parse(&SourceDocument::new(
            RelPath::new("docs/adr/0003-use-postgresql.md").expect("path"),
            text,
        ))
    }

    #[test]
    fn normalizes_full_document() {
        let parsed = parse_sample(SAMPLE);
        let adr = &parsed.adr;
        assert_eq!(adr.id.as_ref().map(|i| i.number), Some(3));
        assert_eq!(
            adr.title.as_ref().map(|t| t.value.as_str()),
            Some("Use PostgreSQL")
        );
        assert_eq!(
            adr.metadata.status.as_ref().map(|s| s.value.as_str()),
            Some("accepted")
        );
        assert_eq!(adr.metadata.decision_makers.len(), 2);
        assert_eq!(
            adr.context.as_ref().map(|c| c.value.as_str()),
            Some("Orders must survive restarts.")
        );
        let options: Vec<_> = adr
            .considered_options
            .as_ref()
            .map(|o| o.options.iter().map(|o| o.title.value.clone()).collect())
            .unwrap_or_default();
        assert_eq!(options, vec!["PostgreSQL", "MongoDB"]);
        let outcome = adr.outcome.as_ref().expect("outcome");
        let chosen = outcome.chosen.as_ref().expect("chosen");
        assert_eq!(chosen.title.value, "PostgreSQL");
        assert_eq!(
            chosen.justification.as_ref().map(|j| j.value.as_str()),
            Some("because the team knows it.")
        );
        let kinds: Vec<_> = outcome.consequences.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            vec![ConsequenceKind::Positive, ConsequenceKind::Negative]
        );
        assert_eq!(adr.references.len(), 2);
        let md = parsed.markdown().expect("markdown");
        assert!(md.chosen_statement.is_some_and(|s| s.leading));
    }

    #[test]
    fn pros_and_cons_belong_to_their_options() {
        let text = "# T\n\n## Considered Options\n\n* PostgreSQL 17\n* MongoDB\n\n## Pros and Cons of the Options\n\n### PostgreSQL\n\nA relational database.\n\n* Good, because known\n* Neutral, because old\n* Bad, because migrations\n* Runs anywhere\n\n### SQLite\n\n* Bad, because single writer\n";
        let adr = parse_sample(text).adr;
        let options = adr.considered_options.expect("options").options;
        assert_eq!(
            options[0].description.as_ref().map(|d| d.value.as_str()),
            Some("A relational database.")
        );
        let kinds: Vec<_> = options[0].arguments.iter().map(|a| a.kind).collect();
        assert_eq!(
            kinds,
            [
                ConsequenceKind::Positive,
                ConsequenceKind::Neutral,
                ConsequenceKind::Negative,
                ConsequenceKind::Unspecified
            ]
        );
        assert!(options[1].arguments.is_empty());
        assert_eq!(adr.unlisted_options.len(), 1);
        assert_eq!(adr.unlisted_options[0].title.value, "SQLite");
        assert_eq!(adr.unlisted_options[0].arguments.len(), 1);
    }

    #[test]
    fn statement_not_first_is_recorded() {
        let text =
            "# T\n\n## Decision Outcome\n\nWe discussed.\n\nChosen option: \"X\", because y.\n";
        let parsed = parse_sample(text);
        let md = parsed.markdown().expect("markdown");
        assert!(md.chosen_statement.is_some_and(|s| !s.leading));
    }

    #[test]
    fn justification_contains_the_block_after_a_colon() {
        for (outcome, expected) in [
            ("\"X\":\n\n* fast\n* cheap", Some("fast\ncheap")),
            (
                "\"X\", because:\n\n* fast\n* cheap",
                Some("because:\n\nfast\ncheap"),
            ),
            (
                "\"X\", because of the following:\n\n* fast\n* cheap",
                Some("because of the following:\n\nfast\ncheap"),
            ),
            (
                "\"X\" for the following reasons:\n\n* fast\n* cheap",
                Some("reasons:\n\nfast\ncheap"),
            ),
            (
                "\"X\", because it is known, and:\n\n* fast\n* cheap",
                Some("because it is known, and:\n\nfast\ncheap"),
            ),
            (
                "\"X\", because:\n\nIt is fast.\n\nLater.",
                Some("because:\n\nIt is fast."),
            ),
            // Nothing follows in the section, or the statement has no colon.
            (
                "\"X\", because:\n\n### Consequences\n\n* Good, because y",
                Some("because:"),
            ),
            (
                "\"X\", because it is fast.\n\n* cheap",
                Some("because it is fast."),
            ),
            ("\"Use X as Y\".", None),
        ] {
            let text = format!("# T\n\n## Decision Outcome\n\nChosen option: {outcome}\n");
            let chosen = parse_sample(&text).adr.outcome.and_then(|o| o.chosen);
            let justification = chosen.expect("chosen").justification.map(|j| j.value);
            assert_eq!(justification.as_deref(), expected, "{text}");
        }
    }

    #[test]
    fn justification_does_not_contain_items_of_the_same_list() {
        let text = "# T\n\n## Decision Outcome\n\n* Chosen option: \"X\", because:\n* fast\n";
        let chosen = parse_sample(text).adr.outcome.and_then(|o| o.chosen);
        let justification = chosen.and_then(|c| c.justification).expect("justification");
        assert_eq!(justification.value, "because:");
    }

    #[test]
    fn issue_40_items_without_keyword_are_not_a_justification() {
        let text = "# T\n\n## Decision Outcome\n\n* Chosen option: \"X\"\n* Works with JavaScript\n* Easy to use from bash\n";
        let parsed = parse_sample(text);
        let chosen = parsed.adr.outcome.and_then(|o| o.chosen).expect("chosen");
        assert!(chosen.justification.is_none());
    }

    #[test]
    fn unterminated_front_matter_is_recorded_and_body_still_parsed() {
        let parsed = parse_sample("---\nstatus: x\n# Title\n");
        let md = parsed.markdown().expect("markdown");
        assert!(md.unterminated_front_matter.is_some());
        assert!(md.front_matter.is_none());
    }

    #[test]
    fn empty_document() {
        let parsed = parse_sample("");
        assert!(parsed.adr.title.is_none());
        assert!(parsed.adr.outcome.is_none());
    }
}
