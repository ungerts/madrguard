//! YAML Architectural Decision Records (YADR, <https://github.com/adr/yadr>).
//!
//! A YADR document is a standalone YAML document whose keys mirror the MADR
//! sections. Parsing builds the span-preserving YAML tree once and maps the
//! known keys into an [`Adr`]; the tree is kept in [`YadrSyntax`] for
//! YADR-specific rules. Option IDs are YAML anchors on the considered
//! options, and `chosen-option.link` refers to an option by alias. String
//! values are Markdown; their links are kept in [`YadrSyntax::links`].

mod links;
pub(crate) mod schema;

use super::metadata::metadata_from_yaml;
use super::yaml::{self, YamlDocument, YamlNode};
use super::{FormatSyntax, InputFormat, ParsedDocument};
use crate::links::{Link, references};
use crate::model::{
    Adr, AdrId, Argument, ChosenOption, Consequence, ConsequenceKind, ConsideredOption,
    ConsideredOptions, DecisionOutcome, Metadata, attach_discussion,
};
use crate::source::{SourceDocument, Spanned};

/// YAML structure of a YADR document.
#[derive(Debug, Clone)]
pub struct YadrSyntax {
    /// The YAML document (absolute spans).
    pub yaml: YamlDocument,
    /// Links and images in string values, located in the source where
    /// possible (otherwise at the whole value).
    pub links: Vec<Link>,
}

impl YadrSyntax {
    /// The root mapping, if the document has one.
    #[must_use]
    pub fn root(&self) -> Option<&YamlNode> {
        self.yaml
            .root
            .as_ref()
            .filter(|r| matches!(r, YamlNode::Mapping { .. }))
    }
}

/// Parses a YADR document. Malformed YAML and a root that is not a mapping
/// yield an incomplete document whose syntax records the problem.
#[must_use]
pub fn parse(document: &SourceDocument) -> ParsedDocument {
    let text = document.text();
    let base = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut syntax = YadrSyntax {
        yaml: yaml::parse(&text[base..], base),
        links: Vec::new(),
    };
    let id = document
        .known_path()
        .and_then(|p| p.file_name())
        .and_then(AdrId::from_file_name);
    let (adr, complete) = match syntax.root() {
        Some(root) if syntax.yaml.error.is_none() => {
            let found = links::extract(text, root);
            let mut adr = normalize(id, root);
            adr.references = references(&found, document);
            syntax.links = found;
            (adr, true)
        }
        _ => (empty(id), false),
    };
    ParsedDocument {
        format: InputFormat::Yadr,
        adr,
        syntax: FormatSyntax::Yaml(syntax),
        complete,
    }
}

fn empty(id: Option<AdrId>) -> Adr {
    Adr {
        format: InputFormat::Yadr,
        id,
        title: None,
        metadata: Metadata::default(),
        context: None,
        decision_drivers: Vec::new(),
        considered_options: None,
        unlisted_options: Vec::new(),
        outcome: None,
        more_information: None,
        references: Vec::new(),
    }
}

fn normalize(id: Option<AdrId>, root: &YamlNode) -> Adr {
    let mut options = considered_options(root.get("considered-options"));
    let anchors: Vec<(&str, &str)> = match root.get("considered-options") {
        Some(YamlNode::Sequence { items, .. }) => items
            .iter()
            .filter_map(|item| Some((item.anchor()?, item.as_scalar()?)))
            .collect(),
        _ => Vec::new(),
    };
    let discussed = discussed_options(root.get("pros-and-cons-of-the-options"), &anchors);
    let unlisted_options = attach_discussion(options.as_mut(), discussed);
    Adr {
        format: InputFormat::Yadr,
        id,
        title: text(root.get("title")),
        metadata: match root.get("metadata") {
            Some(node @ YamlNode::Mapping { .. }) => metadata_from_yaml(node),
            _ => Metadata::default(),
        },
        context: text(root.get("context-and-problem-statement")),
        decision_drivers: texts(root.get("decision-drivers")),
        considered_options: options,
        unlisted_options,
        outcome: outcome(root, &anchors),
        more_information: text(root.get("more-information")),
        references: Vec::new(),
    }
}

/// The trimmed text of a scalar (or alias to one); `None` if absent, null,
/// empty or not a scalar.
fn text(node: Option<&YamlNode>) -> Option<Spanned<String>> {
    let node = node?;
    let value = node.as_resolved_scalar()?.trim();
    (!value.is_empty()).then(|| Spanned::new(value.to_owned(), node.span()))
}

/// The texts of a sequence of scalars.
fn texts(node: Option<&YamlNode>) -> Vec<Spanned<String>> {
    match node {
        Some(YamlNode::Sequence { items, .. }) => {
            items.iter().filter_map(|item| text(Some(item))).collect()
        }
        _ => Vec::new(),
    }
}

fn considered_options(node: Option<&YamlNode>) -> Option<ConsideredOptions> {
    let node = node?;
    let options: Vec<ConsideredOption> = texts(Some(node))
        .into_iter()
        .map(|title| ConsideredOption {
            title,
            description: None,
            arguments: Vec::new(),
        })
        .collect();
    (!options.is_empty()).then(|| ConsideredOptions {
        span: node.span(),
        options,
    })
}

/// The entries of `pros-and-cons-of-the-options`, keyed by option ID or title.
fn discussed_options(node: Option<&YamlNode>, anchors: &[(&str, &str)]) -> Vec<ConsideredOption> {
    let Some(YamlNode::Mapping { entries, .. }) = node else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|(key, value)| {
            let id = key.as_resolved_scalar()?;
            let title = anchors
                .iter()
                .find(|(anchor, _)| *anchor == id)
                .map_or(id, |(_, title)| *title);
            let arguments = match value {
                YamlNode::Mapping { entries, .. } => entries
                    .iter()
                    .filter_map(|(key, value)| {
                        let kind = match key.as_scalar()? {
                            "pros" => ConsequenceKind::Positive,
                            "neutral" => ConsequenceKind::Neutral,
                            "cons" => ConsequenceKind::Negative,
                            _ => return None,
                        };
                        Some((kind, texts(Some(value))))
                    })
                    .flat_map(|(kind, texts)| {
                        texts.into_iter().map(move |text| Argument { kind, text })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Some(ConsideredOption {
                title: Spanned::new(title.trim().to_owned(), key.span()),
                description: text(value.get("description")),
                arguments,
            })
        })
        .collect()
}

fn outcome(root: &YamlNode, anchors: &[(&str, &str)]) -> Option<DecisionOutcome> {
    let node = root
        .get("decision-outcome")
        .filter(|n| matches!(n, YamlNode::Mapping { .. }))?;
    let chosen = node
        .get("chosen-option")
        .and_then(|co| chosen_option(co, anchors));
    let consequences = match node.get("consequences") {
        Some(YamlNode::Mapping { entries, .. }) => entries
            .iter()
            .filter_map(|(key, value)| {
                let kind = match key.as_scalar()? {
                    "positive" | "good" => ConsequenceKind::Positive,
                    "neutral" => ConsequenceKind::Neutral,
                    "negative" | "bad" => ConsequenceKind::Negative,
                    _ => return None,
                };
                Some(
                    texts(Some(value))
                        .into_iter()
                        .map(move |text| Consequence { kind, text }),
                )
            })
            .flatten()
            .collect(),
        _ => Vec::new(),
    };
    Some(DecisionOutcome {
        span: node.span(),
        text: String::new(),
        chosen,
        consequences,
        // The YADR bare template and an upstream example place
        // `confirmation` at the top level; it is read from there too (and
        // reported by `yadr-unknown-key`).
        confirmation: text(node.get("confirmation")).or_else(|| text(root.get("confirmation"))),
    })
}

/// The chosen option. `link` normally is an alias to a considered option.
/// Because the YADR JSON schema cannot express aliases, upstream documents
/// also write the reference as text: an option ID (`"*id"` in the bare
/// template) or a title mentioning it (`YAML (*yaml)` in an example). Such
/// references are resolved to the option's title; other text is kept as is.
fn chosen_option(node: &YamlNode, anchors: &[(&str, &str)]) -> Option<ChosenOption> {
    let link = text(node.get("link"))?;
    let title = match node.get("link") {
        Some(YamlNode::Alias { .. }) => link.value.clone(),
        _ => referenced_option(&link.value, anchors)
            .map_or_else(|| link.value.clone(), str::to_owned),
    };
    Some(ChosenOption {
        title: Spanned::new(title.clone(), link.span),
        statement: Spanned::new(title, link.span),
        justification: text(node.get("justification")),
    })
}

/// The title of the option that a textual link names by ID: the whole text
/// (optionally with a leading `*`), or a `*id` token inside it.
fn referenced_option<'a>(link: &str, anchors: &[(&str, &'a str)]) -> Option<&'a str> {
    let find = |id: &str| {
        anchors
            .iter()
            .find(|(anchor, _)| *anchor == id)
            .map(|(_, title)| *title)
    };
    find(link.strip_prefix('*').unwrap_or(link)).or_else(|| {
        link.match_indices('*').find_map(|(i, _)| {
            let rest = &link[i + 1..];
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .unwrap_or(rest.len());
            find(&rest[..end])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ReferenceTarget;
    use crate::source::RelPath;

    pub(crate) const SAMPLE: &str = "---\nmetadata:\n  status: accepted\n  date: \"2026-01-23\"\n  decision-makers: Alice, Bob\ntitle: Use PostgreSQL\ncontext-and-problem-statement: |\n  Orders must survive restarts.\ndecision-drivers:\n  - durability\nconsidered-options:\n  - &pg PostgreSQL\n  - &mongo 'MongoDB'\npros-and-cons-of-the-options:\n  pg:\n    pros: [&known known by the team]\n    cons: []\ndecision-outcome:\n  chosen-option:\n    link: *pg\n    justification: the team knows it\n  consequences:\n    positive: [*known]\n    neutral: []\n    negative:\n      - licensing review\n  confirmation: code review\nmore-information: see ADR 2\n";

    fn parse_text(text: &str) -> ParsedDocument {
        parse(&SourceDocument::new(
            RelPath::new("docs/adr/0003-use-postgresql.yaml").expect("path"),
            text,
        ))
    }

    #[test]
    fn normalizes_full_document() {
        let parsed = parse_text(SAMPLE);
        assert!(parsed.complete);
        let adr = &parsed.adr;
        assert_eq!(adr.format, InputFormat::Yadr);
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
        assert_eq!(adr.decision_drivers.len(), 1);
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
            &SAMPLE[chosen.title.span.start..chosen.title.span.end],
            "*pg"
        );
        assert_eq!(
            chosen.justification.as_ref().map(|j| j.value.as_str()),
            Some("the team knows it")
        );
        let consequences: Vec<_> = outcome
            .consequences
            .iter()
            .map(|c| (c.kind, c.text.value.as_str()))
            .collect();
        assert_eq!(
            consequences,
            vec![
                (ConsequenceKind::Positive, "known by the team"),
                (ConsequenceKind::Negative, "licensing review"),
            ]
        );
        assert_eq!(
            outcome.confirmation.as_ref().map(|c| c.value.as_str()),
            Some("code review")
        );
        assert!(adr.more_information.is_some());
        assert!(adr.references.is_empty());
        assert!(parsed.yadr().is_some() && parsed.markdown().is_none());
    }

    #[test]
    fn pros_and_cons_belong_to_their_options() {
        let text = "considered-options:\n  - &pg PostgreSQL\n  - MongoDB\npros-and-cons-of-the-options:\n  pg:\n    description: relational\n    pros: [known]\n    neutral: [old]\n    cons: [migrations]\n  MongoDB:\n    pros: [flexible]\n  sqlite:\n    cons: [single writer]\n";
        let adr = parse_text(text).adr;
        let arguments: Vec<Vec<_>> = adr
            .considered_options
            .as_ref()
            .expect("options")
            .options
            .iter()
            .map(|o| {
                o.arguments
                    .iter()
                    .map(|a| (a.kind, a.text.value.as_str()))
                    .collect()
            })
            .collect();
        assert_eq!(
            arguments,
            [
                vec![
                    (ConsequenceKind::Positive, "known"),
                    (ConsequenceKind::Neutral, "old"),
                    (ConsequenceKind::Negative, "migrations"),
                ],
                vec![(ConsequenceKind::Positive, "flexible")],
            ]
        );
        let options = &adr.considered_options.as_ref().expect("options").options;
        assert_eq!(
            options[0].description.as_ref().map(|d| d.value.as_str()),
            Some("relational")
        );
        assert_eq!(adr.unlisted_options.len(), 1);
        assert_eq!(adr.unlisted_options[0].title.value, "sqlite");
    }

    #[test]
    fn link_by_option_id_string_and_bare_template_keys() {
        let text = "title: T\nconsidered-options:\n  - &a Option A\ndecision-outcome:\n  chosen-option:\n    link: \"*a\"\n    justification: TODO\n  consequences:\n    good: [x]\n    bad: [y]\n";
        let outcome = parse_text(text).adr.outcome.expect("outcome");
        assert_eq!(
            outcome.chosen.map(|c| c.title.value),
            Some("Option A".to_owned())
        );
        let kinds: Vec<_> = outcome.consequences.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            vec![ConsequenceKind::Positive, ConsequenceKind::Negative]
        );
    }

    #[test]
    fn link_text_mentioning_an_option_id_and_top_level_confirmation() {
        let text = "considered-options:\n  - &md Markdown\n  - &yaml '[YAML](https://yaml.org/)'\ndecision-outcome:\n  chosen-option:\n    link: YAML (*yaml)\nconfirmation: survey\n";
        let outcome = parse_text(text).adr.outcome.expect("outcome");
        assert_eq!(
            outcome.chosen.map(|c| c.title.value),
            Some("[YAML](https://yaml.org/)".to_owned())
        );
        assert_eq!(
            outcome.confirmation.map(|c| c.value),
            Some("survey".to_owned())
        );
        // Unknown IDs and plain titles stay as written.
        assert_eq!(
            referenced_option("Other (*nope)", &[("md", "Markdown")]),
            None
        );
        assert_eq!(
            referenced_option("md", &[("md", "Markdown")]),
            Some("Markdown")
        );
    }

    #[test]
    fn references_from_links_in_values() {
        let text = "title: T\nmore-information: |\n  See [ADR 2](0002-other.yaml), [notes](notes.md) and <https://example.org>.\n";
        let parsed = parse_text(text);
        let targets: Vec<_> = parsed.adr.references.iter().map(|r| &r.target).collect();
        assert!(matches!(
            targets.as_slice(),
            [
                ReferenceTarget::Adr { .. },
                ReferenceTarget::Local { .. },
                ReferenceTarget::External { .. }
            ]
        ));
        let links = &parsed.yadr().expect("yadr").links;
        assert_eq!(links.len(), 3);
        assert_eq!(
            &text[links[0].span.start..links[0].span.end],
            "[ADR 2](0002-other.yaml)"
        );
    }

    #[test]
    fn empty_values_are_absent() {
        let text = "title:\ncontext-and-problem-statement: ''\nconsidered-options: []\ndecision-outcome:\n  chosen-option:\n    link:\n";
        let parsed = parse_text(text);
        assert!(parsed.complete);
        let adr = parsed.adr;
        assert!(adr.title.is_none() && adr.context.is_none());
        assert!(adr.considered_options.is_none());
        assert!(adr.outcome.expect("outcome").chosen.is_none());
    }

    #[test]
    fn syntax_errors_and_non_mappings_are_incomplete() {
        for text in ["title: [unclosed\n", "- a\n- b\n", "", "just text\n"] {
            let parsed = parse_text(text);
            assert!(!parsed.complete, "{text:?}");
            assert!(parsed.adr.title.is_none());
        }
    }

    #[test]
    fn bom_and_crlf() {
        let text = "\u{feff}title: Zürich\r\nconsidered-options:\r\n  - A\r\n";
        let parsed = parse_text(text);
        assert!(parsed.complete);
        let title = parsed.adr.title.expect("title");
        assert_eq!(&text[title.span.start..title.span.end], "Zürich");
    }
}
