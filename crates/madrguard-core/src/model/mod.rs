//! The normalized, format-independent ADR model.
//!
//! Format parsers (MADR today, YADR in the future) populate [`Adr`] directly.
//! The model contains *semantic* information only: Markdown heading levels or
//! list markers do not belong here. Every value keeps the [`Span`] it was
//! derived from, so semantic rules can point diagnostics at the original text.
//! Optional fields are `None`/empty when the document does not provide them;
//! nothing is invented.

use serde::Serialize;

use crate::formats::InputFormat;
use crate::source::{RelPath, Span, Spanned};

/// A normalized Architectural Decision Record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adr {
    /// The format the ADR was written in.
    pub format: InputFormat,
    /// Identifier derived from the file name (for example `0007`).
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
    /// Decision outcome, `None` if the element is absent.
    pub outcome: Option<DecisionOutcome>,
    /// Additional information.
    pub more_information: Option<Spanned<String>>,
    /// References to other ADRs and external resources.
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

/// One considered option.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConsideredOption {
    /// Option title.
    pub title: Spanned<String>,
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

/// Valence of a consequence.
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
