//! The normalized, format-independent ADR model.
//!
//! Format parsers (MADR and YADR) populate [`Adr`] directly.
//! The model contains *semantic* information only: Markdown heading levels or
//! list markers do not belong here. Every value keeps the [`Span`] it was
//! derived from, so semantic rules can point diagnostics at the original text.
//! Optional fields are `None`/empty when the document does not provide them;
//! nothing is invented.

use std::collections::HashMap;

use serde::Serialize;

use crate::formats::InputFormat;
use crate::source::{RelPath, Span, Spanned};

/// A normalized Architectural Decision Record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adr {
    /// The format the ADR was written in.
    pub format: InputFormat,
    /// Identifier derived from the file name (for example `0007`), if that is
    /// known.
    pub id: Option<AdrId>,
    /// Title of the decision.
    pub title: Option<Spanned<String>>,
    /// Structured metadata (status, date, people, ...).
    pub metadata: Metadata,
    /// Context and problem statement. `Some` with empty text means the
    /// element exists but has no content.
    pub context: Option<Spanned<String>>,
    /// Decision drivers.
    pub decision_drivers: Vec<Spanned<String>>,
    /// Considered options, `None` if the element is absent.
    pub considered_options: Option<ConsideredOptions>,
    /// Options whose pros and cons are discussed although they are not among
    /// the considered options.
    pub unlisted_options: Vec<ConsideredOption>,
    /// Decision outcome, `None` if the element is absent.
    pub outcome: Option<DecisionOutcome>,
    /// Additional information.
    pub more_information: Option<Spanned<String>>,
    /// References to other ADRs and external resources. Relative links are
    /// left out if the path of the document is unknown.
    pub references: Vec<Reference>,
}

/// An ADR identifier taken from the file name, such as `0042` in
/// `0042-use-rust.md`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct AdrId {
    /// Numeric value.
    pub number: u32,
    /// Digits exactly as written, including leading zeros.
    pub digits: String,
}

impl AdrId {
    /// Parses the leading `NNNN-` number of a file name.
    #[must_use]
    pub fn from_file_name(name: &str) -> Option<Self> {
        let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || !name[digits.len()..].starts_with('-') {
            return None;
        }
        Some(Self {
            number: digits.parse().ok()?,
            digits,
        })
    }
}

/// Optional metadata of an ADR.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Metadata {
    /// Status such as `accepted` or `superseded by ADR-0123`.
    pub status: Option<Spanned<String>>,
    /// Date of the last update, as written.
    pub date: Option<Spanned<String>>,
    /// Date on which the decision should be reviewed, as written (a madrguard
    /// extension of the MADR and YADR metadata).
    pub review_date: Option<Spanned<String>>,
    /// Date of the last completed review, as written (a madrguard extension).
    pub last_reviewed: Option<Spanned<String>>,
    /// People who made the decision.
    pub decision_makers: Vec<Spanned<String>>,
    /// People consulted.
    pub consulted: Vec<Spanned<String>>,
    /// People informed.
    pub informed: Vec<Spanned<String>>,
    /// Classification of the decision.
    pub decision_type: Option<Spanned<String>>,
    /// Tags.
    pub tags: Vec<Spanned<String>>,
}

/// The considered-options element.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConsideredOptions {
    /// Location of the whole element.
    pub span: Span,
    /// The options in order.
    pub options: Vec<ConsideredOption>,
}

impl ConsideredOptions {
    /// Index of the option that `title` refers to. Titles are compared
    /// case-insensitively, ignoring punctuation; an equal title wins over
    /// one that merely starts with the other.
    #[must_use]
    pub fn position(&self, title: &str) -> Option<usize> {
        TitleIndex::new(&self.normalized_titles()).position(title)
    }

    fn normalized_titles(&self) -> Vec<String> {
        self.options
            .iter()
            .map(|o| normalize_title(&o.title.value))
            .collect()
    }
}

/// Finds options by title without comparing each title with every option.
///
/// The normalized titles form a trie of words, so building the index and
/// looking up a title take time proportional to the length of the titles.
struct TitleIndex<'t> {
    /// The first node is the root.
    nodes: Vec<TitleNode>,
    /// Child nodes by parent node and next word. One map for the whole trie
    /// keeps the index cheap for the usual handful of options.
    children: HashMap<(usize, &'t str), usize>,
}

struct TitleNode {
    /// First option whose title ends at this node.
    exact: Option<usize>,
    /// First option whose title ends at or below this node.
    first: usize,
}

impl<'t> TitleIndex<'t> {
    /// Builds the index from the normalized titles of the options.
    fn new(titles: &'t [String]) -> Self {
        let mut nodes = vec![TitleNode {
            exact: None,
            first: 0,
        }];
        let mut children = HashMap::new();
        for (index, title) in titles.iter().enumerate() {
            if title.is_empty() {
                continue;
            }
            let mut node = 0;
            for word in title.split(' ') {
                node = *children.entry((node, word)).or_insert_with(|| {
                    nodes.push(TitleNode {
                        exact: None,
                        first: index,
                    });
                    nodes.len() - 1
                });
            }
            nodes[node].exact.get_or_insert(index);
        }
        Self { nodes, children }
    }

    /// See [`ConsideredOptions::position`].
    fn position(&self, title: &str) -> Option<usize> {
        let wanted = normalize_title(title);
        if wanted.is_empty() {
            return None;
        }
        let mut node = 0;
        // First option whose title is a proper prefix of the wanted one.
        let mut shorter: Option<usize> = None;
        for word in wanted.split(' ') {
            shorter = shorter.into_iter().chain(self.nodes[node].exact).min();
            match self.children.get(&(node, word)) {
                Some(&child) => node = child,
                None => return shorter,
            }
        }
        let node = &self.nodes[node];
        node.exact
            .or_else(|| shorter.into_iter().chain([node.first]).min())
    }
}

/// Lowercases a title and reduces it to words separated by single spaces.
pub(crate) fn normalize_title(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether two normalized titles are equal or one starts with the other,
/// ending at a word boundary.
pub(crate) fn titles_match(option: &str, chosen: &str) -> bool {
    option == chosen
        || option
            .strip_prefix(chosen)
            .is_some_and(|rest| rest.starts_with(' '))
        || chosen
            .strip_prefix(option)
            .is_some_and(|rest| rest.starts_with(' '))
}

/// Moves descriptions and arguments of the `discussed` options to the
/// matching considered options; returns the options that match none.
pub(crate) fn attach_discussion(
    considered: Option<&mut ConsideredOptions>,
    discussed: Vec<ConsideredOption>,
) -> Vec<ConsideredOption> {
    let Some(considered) = considered else {
        return discussed;
    };
    if discussed.is_empty() {
        return discussed;
    }
    let titles = considered.normalized_titles();
    let index = TitleIndex::new(&titles);
    let mut unlisted = Vec::new();
    for option in discussed {
        match index.position(&option.title.value) {
            Some(index) => {
                let target = &mut considered.options[index];
                target.description = target.description.take().or(option.description);
                target.arguments.extend(option.arguments);
            }
            None => unlisted.push(option),
        }
    }
    unlisted
}

/// One considered option.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConsideredOption {
    /// Option title.
    pub title: Spanned<String>,
    /// Text that describes the option where its pros and cons are discussed.
    pub description: Option<Spanned<String>>,
    /// Pros, cons and neutral arguments, in order.
    pub arguments: Vec<Argument>,
}

/// An argument for or against an option.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Argument {
    /// Valence.
    pub kind: ConsequenceKind,
    /// Text.
    pub text: Spanned<String>,
}

/// The decision outcome element.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DecisionOutcome {
    /// Location of the whole element.
    pub span: Span,
    /// Text of the outcome itself, including subsections other than
    /// consequences and confirmation.
    pub text: String,
    /// The chosen option, if it could be identified.
    pub chosen: Option<ChosenOption>,
    /// Consequences of the decision.
    pub consequences: Vec<Consequence>,
    /// How compliance with the decision is confirmed.
    pub confirmation: Option<Spanned<String>>,
}

/// The chosen option and its justification.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChosenOption {
    /// Title of the chosen option, as referenced in the outcome.
    pub title: Spanned<String>,
    /// The statement that names the chosen option.
    pub statement: Spanned<String>,
    /// The justification, if one was recognized. For MADR this is a
    /// heuristic based on rationale keywords, not proof of a good reason.
    pub justification: Option<Spanned<String>>,
}

/// Valence of a consequence or an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConsequenceKind {
    /// "Good, because ..."
    Positive,
    /// "Neutral, because ..."
    Neutral,
    /// "Bad, because ..."
    Negative,
    /// Not classified.
    Unspecified,
}

/// A consequence of the decision.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Consequence {
    /// Valence.
    pub kind: ConsequenceKind,
    /// Text.
    pub text: Spanned<String>,
}

/// What a reference points to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum ReferenceTarget {
    /// Another ADR, by resolved path.
    Adr {
        /// Project-relative path of the referenced ADR.
        path: RelPath,
    },
    /// Another local file.
    Local {
        /// Project-relative path.
        path: RelPath,
    },
    /// An external resource.
    External {
        /// The URL.
        url: String,
    },
}

/// A reference from the ADR to another ADR or resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    /// Target.
    pub target: ReferenceTarget,
    /// Where the reference occurs.
    pub span: Span,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(titles: &[&str]) -> ConsideredOptions {
        let options = titles
            .iter()
            .map(|title| ConsideredOption {
                title: Spanned::new((*title).to_owned(), Span::new(0, 0)),
                description: None,
                arguments: Vec::new(),
            })
            .collect();
        ConsideredOptions {
            span: Span::new(0, 0),
            options,
        }
    }

    #[test]
    fn option_position_prefers_equal_titles() {
        let options = options(&["Go with modules", "\"Go\"", "Rust – native", "!"]);
        assert_eq!(options.position("go"), Some(1));
        assert_eq!(options.position("Rust"), Some(2));
        assert_eq!(options.position("Rus"), None);
        assert_eq!(options.position("?"), None);
    }

    /// The index must agree with comparing the title with every option.
    #[test]
    fn option_position_agrees_with_pairwise_comparison() {
        let titles = [
            "a", "b", "a b", "a c", "a b c", "ab", "A-B", "!", "a b c d", "b a",
        ];
        for x in titles {
            for y in titles {
                for z in titles {
                    let options = options(&[x, y, z]);
                    let normalized = [x, y, z].map(normalize_title);
                    for title in titles {
                        let wanted = normalize_title(title);
                        let expected = normalized
                            .iter()
                            .position(|t| *t == wanted)
                            .or_else(|| {
                                normalized
                                    .iter()
                                    .position(|t| !t.is_empty() && titles_match(t, &wanted))
                            })
                            .filter(|_| !wanted.is_empty());
                        assert_eq!(
                            options.position(title),
                            expected,
                            "{title:?} in {:?}",
                            [x, y, z]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn adr_id_from_file_name() {
        assert_eq!(
            AdrId::from_file_name("0042-use-rust.md"),
            Some(AdrId {
                number: 42,
                digits: "0042".into()
            })
        );
        assert_eq!(AdrId::from_file_name("use-rust.md"), None);
        assert_eq!(AdrId::from_file_name("0042_use.md"), None);
        assert_eq!(AdrId::from_file_name("99999999999-x.md"), None);
    }
}
