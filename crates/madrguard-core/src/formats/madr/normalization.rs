//! Conversion of Markdown syntax into the format-independent [`Adr`] model.

use super::sections::MadrSection;
use super::syntax::{BlockKind, ChosenStatement, MarkdownSyntax, Section};
use crate::formats::InputFormat;
use crate::formats::metadata::metadata_from_yaml;
use crate::links::references;
use crate::model::{
    Adr, AdrId, Argument, ChosenOption, Consequence, ConsequenceKind, ConsideredOption,
    ConsideredOptions, DecisionOutcome, attach_discussion,
};
use crate::source::{SourceDocument, Span, Spanned};

/// Phrases that introduce the chosen option (lowercase, ASCII).
const STATEMENT_PREFIXES: &[&str] = &[
    "chosen option",
    "chosen alternative",
    "selected option",
    "selected alternative",
    "we chose option",
    "we chose alternative",
];

/// Whole words that introduce a justification.
const RATIONALE_KEYWORDS: &[&str] = &[
    "because",
    "since",
    "as",
    "rationale",
    "reason",
    "reasons",
    "reasoning",
    "justification",
    "justified",
    "motivation",
    "motivated",
];

/// Builds the normalized ADR and records Markdown-specific outcome placement
/// in `syntax`.
pub(crate) fn normalize(document: &SourceDocument, syntax: &mut MarkdownSyntax) -> Adr {
    let id = document
        .known_path()
        .and_then(|p| p.file_name())
        .and_then(AdrId::from_file_name);
    let title = syntax
        .titles()
        .next()
        .map(|h| Spanned::new(h.text.clone(), h.span));
    let metadata = syntax
        .front_matter
        .as_ref()
        .and_then(|fm| fm.yaml.root.as_ref())
        .map(metadata_from_yaml)
        .unwrap_or_default();

    let context = syntax
        .section(MadrSection::Context)
        .map(|s| section_text(syntax, s));
    let decision_drivers = syntax
        .section(MadrSection::DecisionDrivers)
        .map(|s| list_items(syntax, s))
        .unwrap_or_default();
    let mut considered_options =
        syntax
            .section(MadrSection::ConsideredOptions)
            .map(|s| ConsideredOptions {
                span: s.span,
                options: list_items(syntax, s)
                    .into_iter()
                    .map(|item| ConsideredOption {
                        title: Spanned::new(strip_quotes(&item.value).to_owned(), item.span),
                        description: None,
                        arguments: Vec::new(),
                    })
                    .collect(),
            });
    let discussed = syntax
        .section(MadrSection::ProsAndCons)
        .map(|s| discussed_options(syntax, s))
        .unwrap_or_default();
    let unlisted_options = attach_discussion(considered_options.as_mut(), discussed);

    let (outcome, statement) = match syntax.section(MadrSection::DecisionOutcome) {
        Some(section) => {
            let (chosen, statement) = chosen_option(syntax, section);
            let outcome = DecisionOutcome {
                span: section.span,
                text: outcome_text(syntax, section),
                chosen,
                consequences: syntax
                    .section(MadrSection::Consequences)
                    .map(|s| consequences(syntax, s))
                    .unwrap_or_default(),
                confirmation: syntax
                    .section(MadrSection::Confirmation)
                    .map(|s| section_text(syntax, s)),
            };
            (Some(outcome), statement)
        }
        None => (None, None),
    };
    syntax.chosen_statement = statement;

    let more_information = syntax
        .section(MadrSection::MoreInformation)
        .map(|s| section_text(syntax, s));

    let references = references(&syntax.links, document);

    Adr {
        format: InputFormat::Madr,
        id,
        title,
        metadata,
        context,
        decision_drivers,
        considered_options,
        unlisted_options,
        outcome,
        more_information,
        references,
    }
}

fn section_text(syntax: &MarkdownSyntax, section: &Section) -> Spanned<String> {
    let text = syntax
        .blocks_of(section)
        .filter(|b| b.is_content())
        .map(|b| b.text.as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Spanned::new(text, section.span)
}

/// Text of the Decision Outcome: its direct content and the content of its
/// subsections, except Consequences and Confirmation, which the model keeps
/// separately. An outcome written only as subsections (`### Option 2`) thus
/// still has text.
fn outcome_text(syntax: &MarkdownSyntax, section: &Section) -> String {
    let mut parts = Vec::new();
    collect_outcome_text(syntax, section, &mut parts);
    parts.join("\n\n")
}

fn collect_outcome_text(syntax: &MarkdownSyntax, section: &Section, parts: &mut Vec<String>) {
    parts.extend(
        syntax
            .blocks_of(section)
            .filter(|b| b.is_content())
            .map(|b| b.text.clone())
            .filter(|t| !t.is_empty()),
    );
    for &child in &section.children {
        let child = &syntax.sections[child];
        let heading = syntax.heading_of(child);
        if matches!(
            heading.known,
            Some(MadrSection::Consequences | MadrSection::Confirmation)
        ) {
            continue;
        }
        parts.push(heading.text.clone());
        collect_outcome_text(syntax, child, parts);
    }
}

fn list_items(syntax: &MarkdownSyntax, section: &Section) -> Vec<Spanned<String>> {
    syntax
        .blocks_of(section)
        .filter(|b| matches!(b.kind, BlockKind::List { .. }))
        .flat_map(|b| b.items.iter())
        .map(|&i| &syntax.list_items[i])
        .map(|item| Spanned::new(item.text.clone(), item.span))
        .collect()
}

fn consequences(syntax: &MarkdownSyntax, section: &Section) -> Vec<Consequence> {
    list_items(syntax, section)
        .into_iter()
        .map(|item| Consequence {
            kind: valence(&item.value),
            text: item,
        })
        .collect()
}

/// Valence from the leading word of the template: "Good, because ...".
fn valence(text: &str) -> ConsequenceKind {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("good") {
        ConsequenceKind::Positive
    } else if lower.starts_with("bad") {
        ConsequenceKind::Negative
    } else if lower.starts_with("neutral") {
        ConsequenceKind::Neutral
    } else {
        ConsequenceKind::Unspecified
    }
}

/// The subsections of Pros and Cons of the Options: one option each, with an
/// optional description and a list of arguments.
fn discussed_options(syntax: &MarkdownSyntax, section: &Section) -> Vec<ConsideredOption> {
    section
        .children
        .iter()
        .map(|&child| {
            let section = &syntax.sections[child];
            let heading = syntax.heading_of(section);
            let paragraphs: Vec<_> = syntax
                .blocks_of(section)
                .filter(|b| b.kind == BlockKind::Paragraph && !b.text.is_empty())
                .collect();
            let description = paragraphs.first().zip(paragraphs.last()).map(|(a, b)| {
                let text: Vec<&str> = paragraphs.iter().map(|b| b.text.as_str()).collect();
                Spanned::new(text.join("\n\n"), Span::new(a.span.start, b.span.end))
            });
            ConsideredOption {
                title: Spanned::new(strip_quotes(&heading.text).to_owned(), heading.span),
                description,
                arguments: list_items(syntax, section)
                    .into_iter()
                    .map(|item| Argument {
                        kind: valence(&item.value),
                        text: item,
                    })
                    .collect(),
            }
        })
        .collect()
}

/// A paragraph or top-level list item of the Decision Outcome section.
struct Unit<'a> {
    text: &'a str,
    span: Span,
    /// Index of the unit's block among the section's blocks.
    block: usize,
}

fn outcome_units<'a>(syntax: &'a MarkdownSyntax, section: &'a Section) -> Vec<Unit<'a>> {
    let mut units = Vec::new();
    for (position, block) in syntax
        .blocks_of(section)
        .filter(|b| b.is_content())
        .enumerate()
    {
        match block.kind {
            BlockKind::List { .. } => {
                for &i in &block.items {
                    let item = &syntax.list_items[i];
                    units.push(Unit {
                        text: &item.text,
                        span: item.span,
                        block: position,
                    });
                }
            }
            _ => units.push(Unit {
                text: &block.text,
                span: block.span,
                block: position,
            }),
        }
    }
    units
}

fn chosen_option(
    syntax: &MarkdownSyntax,
    section: &Section,
) -> (Option<ChosenOption>, Option<ChosenStatement>) {
    let units = outcome_units(syntax, section);
    let Some(first) = units.first() else {
        return (None, None);
    };
    for (index, unit) in units.iter().enumerate() {
        let Some((offset, prefix_len)) = find_statement(unit.text) else {
            continue;
        };
        let statement_text = &unit.text[offset..];
        let rest = &statement_text[prefix_len..];
        let (title, remainder) = split_title(rest);
        if !title.chars().any(char::is_alphanumeric) {
            // "Chosen option:" without an option name does not name the
            // chosen option; MG106 reports it instead of MG108 reporting an
            // empty title.
            continue;
        }
        // "Chosen option: X, because:" followed by a list of reasons. Words of
        // the statement are kept, because they can be a reason themselves.
        let reasons = units
            .get(index + 1)
            .filter(|next| remainder.trim_end().ends_with(':') && next.block != unit.block)
            .map(|next| {
                units[index + 1..]
                    .iter()
                    .filter(|u| u.block == next.block)
                    .map(|u| u.text)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|t| !t.is_empty());
        let justification = match (find_justification(remainder), reasons) {
            (Some(words), Some(reasons)) => Some(format!("{words}\n\n{reasons}")),
            (words, reasons) => words.map(str::to_owned).or(reasons),
        };
        let chosen = ChosenOption {
            title: Spanned::new(title.to_owned(), unit.span),
            statement: Spanned::new(statement_text.to_owned(), unit.span),
            justification: justification.map(|j| Spanned::new(j, unit.span)),
        };
        let statement = ChosenStatement {
            span: unit.span,
            first_content: first.span,
            leading: index == 0 && offset == 0,
        };
        return (Some(chosen), Some(statement));
    }
    (None, None)
}

/// Finds a statement prefix at a word boundary; returns its byte offset and
/// the length of the prefix including an optional colon.
fn find_statement(text: &str) -> Option<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let mut best: Option<(usize, usize)> = None;
    for prefix in STATEMENT_PREFIXES {
        let mut from = 0;
        while let Some(found) = lower[from..].find(prefix) {
            let start = from + found;
            from = start + prefix.len();
            let boundary_before = lower[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let after = &lower[start + prefix.len()..];
            let colon = usize::from(after.starts_with(':'));
            let boundary_after = after[colon..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
            if boundary_before && boundary_after {
                if best.is_none_or(|(b, _)| start < b) {
                    best = Some((start, prefix.len() + colon));
                }
                break;
            }
        }
    }
    best
}

/// Splits the text after the statement prefix into the option title and the
/// remainder.
fn split_title(rest: &str) -> (&str, &str) {
    let trimmed = rest.trim_start();
    let mut chars = trimmed.char_indices();
    if let Some((_, open)) = chars.next() {
        let close = match open {
            '"' => Some('"'),
            '“' => Some('”'),
            '„' => Some('“'),
            '«' => Some('»'),
            '\'' => Some('\''),
            '‘' => Some('’'),
            _ => None,
        };
        if let Some(close) = close {
            // A title that itself starts with a quote, written in doubled
            // quotes: `""A" and "B""` names the option `A" and "B`.
            let doubled_open: String = [open, open].iter().collect();
            let doubled_close: String = [close, close].iter().collect();
            if let Some(body) = trimmed.strip_prefix(doubled_open.as_str())
                && let Some(end) = body.find(doubled_close.as_str())
                && !body[..end].trim().is_empty()
            {
                return (body[..end].trim(), &body[end + doubled_close.len()..]);
            }
            let body = &trimmed[open.len_utf8()..];
            if let Some(end) = body.find(close) {
                return (body[..end].trim(), &body[end + close.len_utf8()..]);
            }
        }
    }
    // Unquoted: the title runs until a comma, semicolon or rationale keyword.
    let mut end = trimmed.len();
    if let Some(i) = trimmed.find([',', ';']) {
        end = i;
    }
    if let Some((i, _)) = words(trimmed).find(|(_, w)| is_keyword(w)) {
        end = end.min(i);
    }
    let title = trimmed[..end].trim().trim_end_matches('.').trim();
    (title, &trimmed[end..])
}

fn find_justification(remainder: &str) -> Option<&str> {
    words(remainder)
        .find(|(_, w)| is_keyword(w))
        .map(|(i, _)| remainder[i..].trim())
        .filter(|j| !j.is_empty())
}

fn is_keyword(word: &str) -> bool {
    RATIONALE_KEYWORDS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(word))
}

/// Iterates over alphanumeric words with their byte offsets.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut result = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                result.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        result.push((s, &text[s..]));
    }
    result.into_iter()
}

fn strip_quotes(text: &str) -> &str {
    let t = text.trim();
    for (open, close) in [('"', '"'), ('“', '”'), ('\'', '\'')] {
        if let Some(inner) = t.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            return inner.trim();
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_prefix_at_word_boundary() {
        assert_eq!(find_statement("Chosen option: \"X\""), Some((0, 14)));
        assert_eq!(find_statement("We chose option \"X\""), Some((0, 15)));
        assert_eq!(find_statement("Prechosen option: X"), None);
        assert_eq!(
            find_statement("Long talk. Chosen option: X"),
            Some((11, 14))
        );
    }

    #[test]
    fn title_extraction() {
        assert_eq!(
            split_title(" \"PostgreSQL\", because it fits").0,
            "PostgreSQL"
        );
        assert_eq!(split_title(" “Use X as Y”, because").0, "Use X as Y");
        assert_eq!(split_title(" PostgreSQL, because it fits").0, "PostgreSQL");
        assert_eq!(split_title(" PostgreSQL because it fits").0, "PostgreSQL");
        assert_eq!(split_title(" PostgreSQL.").0, "PostgreSQL");
        // A title that contains quotes, written in doubled quotes.
        assert_eq!(
            split_title(" \"\"A\" and \"B\"\", because it fits").0,
            "A\" and \"B"
        );
        assert_eq!(split_title(" \"\", because it fits").0, "");
    }

    #[test]
    fn justification_requires_whole_keyword() {
        // Regression for madrlint issue #40.
        assert!(find_justification(". The value was 5.").is_none());
        assert!(find_justification(", which is reasonable and easy.").is_none());
        assert!(find_justification(" in JavaScript and bash").is_none());
        assert_eq!(
            find_justification(", because it fits."),
            Some("because it fits.")
        );
        assert_eq!(find_justification(", as it fits."), Some("as it fits."));
        assert_eq!(
            find_justification(". Rationale: speed."),
            Some("Rationale: speed.")
        );
    }

    #[test]
    fn quoted_title_words_are_not_keywords() {
        let (title, rest) = split_title(" \"Use X as Y\".");
        assert_eq!(title, "Use X as Y");
        assert!(find_justification(rest).is_none());
    }
}
