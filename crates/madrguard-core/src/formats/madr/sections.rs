//! The sections defined by the MADR 4 template.

use serde::Serialize;

/// A section heading defined by the MADR template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MadrSection {
    /// `## Context and Problem Statement`
    Context,
    /// `## Decision Drivers`
    DecisionDrivers,
    /// `## Considered Options`
    ConsideredOptions,
    /// `## Decision Outcome`
    DecisionOutcome,
    /// `### Consequences` (under Decision Outcome)
    Consequences,
    /// `### Confirmation` (under Decision Outcome)
    Confirmation,
    /// `## Pros and Cons of the Options`
    ProsAndCons,
    /// `## More Information`
    MoreInformation,
}

impl MadrSection {
    /// All template sections in template order.
    pub const ALL: &'static [MadrSection] = &[
        MadrSection::Context,
        MadrSection::DecisionDrivers,
        MadrSection::ConsideredOptions,
        MadrSection::DecisionOutcome,
        MadrSection::Consequences,
        MadrSection::Confirmation,
        MadrSection::ProsAndCons,
        MadrSection::MoreInformation,
    ];

    /// The canonical heading text.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            MadrSection::Context => "Context and Problem Statement",
            MadrSection::DecisionDrivers => "Decision Drivers",
            MadrSection::ConsideredOptions => "Considered Options",
            MadrSection::DecisionOutcome => "Decision Outcome",
            MadrSection::Consequences => "Consequences",
            MadrSection::Confirmation => "Confirmation",
            MadrSection::ProsAndCons => "Pros and Cons of the Options",
            MadrSection::MoreInformation => "More Information",
        }
    }

    /// Accepted heading texts, lowercase.
    #[must_use]
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            MadrSection::Context => &[
                "context and problem statement",
                "context and problem",
                "context",
            ],
            MadrSection::DecisionDrivers => &["decision drivers"],
            MadrSection::ConsideredOptions => &[
                "considered options",
                "considered alternatives",
                "explored options",
                "explored alternatives",
            ],
            MadrSection::DecisionOutcome => &["decision outcome"],
            MadrSection::Consequences => &["consequences"],
            MadrSection::Confirmation => &["confirmation"],
            MadrSection::ProsAndCons => &[
                "pros and cons of the options",
                "pros and cons of the alternatives",
            ],
            MadrSection::MoreInformation => &["more information"],
        }
    }

    /// Heading level used by the template.
    #[must_use]
    pub fn expected_level(self) -> u8 {
        match self {
            MadrSection::Consequences | MadrSection::Confirmation => 3,
            _ => 2,
        }
    }

    /// Identifies a heading by its text (case-insensitive, whitespace- and
    /// trailing-colon-tolerant).
    #[must_use]
    pub fn from_heading(text: &str) -> Option<Self> {
        let normalized = normalize_heading(text);
        MadrSection::ALL
            .iter()
            .copied()
            .find(|section| section.aliases().contains(&normalized.as_str()))
    }
}

/// Lowercases, collapses whitespace, and drops a trailing colon.
#[must_use]
pub fn normalize_heading(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_end_matches(':').trim_end().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_aliases_case_insensitively() {
        assert_eq!(
            MadrSection::from_heading("Context"),
            Some(MadrSection::Context)
        );
        assert_eq!(
            MadrSection::from_heading("  considered   ALTERNATIVES: "),
            Some(MadrSection::ConsideredOptions)
        );
        assert_eq!(MadrSection::from_heading("Contextual stuff"), None);
    }
}
