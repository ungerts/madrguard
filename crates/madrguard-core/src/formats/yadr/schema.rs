//! The structure of a YADR document, after `schemas/yadr-schema.json` of
//! <https://github.com/adr/yadr> (release 0.1.0).
//!
//! The table drives the YADR rules: unknown keys, value types and required
//! elements. YAML anchors and aliases, which the JSON schema cannot express,
//! are handled by the parser.

use super::super::yaml::YamlNode;

/// The expected shape of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A string (any non-null scalar).
    Text,
    /// A sequence of strings.
    TextList,
    /// A mapping with the given keys.
    Map(&'static [Field]),
    /// A mapping from free keys (option IDs) to mappings with the given keys.
    Entries(&'static [Field]),
}

impl Shape {
    /// Description for diagnostics.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Shape::Text => "a string",
            Shape::TextList => "a sequence of strings",
            Shape::Map(_) | Shape::Entries(_) => "a mapping",
        }
    }
}

/// Whether and by whom a missing element is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    /// Optional.
    Optional,
    /// Required by the schema and reported by a format-independent rule
    /// (for example `title` by `missing-title`).
    Covered,
    /// Required by the schema and reported by `yadr-missing-element`.
    Required,
}

/// A known key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Field {
    /// The key.
    pub key: &'static str,
    /// Expected value.
    pub shape: Shape,
    /// Whether it must be present.
    pub presence: Presence,
}

const fn field(key: &'static str, shape: Shape, presence: Presence) -> Field {
    Field {
        key,
        shape,
        presence,
    }
}

use Presence::{Covered, Optional, Required};
use Shape::{Entries, Map, Text, TextList};

const METADATA: &[Field] = &[
    field("status", Text, Optional),
    field("date", Text, Optional),
    // Not in the schema: madrguard extensions, read by `review-due`.
    field("review-date", Text, Optional),
    field("last-reviewed", Text, Optional),
    field("decision-makers", Text, Optional),
    field("consulted", Text, Optional),
    field("informed", Text, Optional),
];

const PROS_AND_CONS: &[Field] = &[
    field("description", Text, Optional),
    field("pros", TextList, Required),
    field("neutral", TextList, Optional),
    field("cons", TextList, Required),
];

const CHOSEN_OPTION: &[Field] = &[
    field("link", Text, Covered),
    field("justification", Text, Covered),
];

/// Consequence keys. `good` and `bad` are not in the schema (see
/// [`LEGACY_KEYS`]).
const CONSEQUENCES: &[Field] = &[
    field("positive", TextList, Optional),
    field("neutral", TextList, Required),
    field("negative", TextList, Optional),
];

const DECISION_OUTCOME: &[Field] = &[
    field("chosen-option", Map(CHOSEN_OPTION), Covered),
    field("consequences", Map(CONSEQUENCES), Required),
    field("confirmation", Text, Optional),
];

/// Top-level keys, in template order.
pub(crate) const ROOT: &[Field] = &[
    field("metadata", Map(METADATA), Optional),
    field("title", Text, Covered),
    field("context-and-problem-statement", Text, Covered),
    field("decision-drivers", TextList, Required),
    field("considered-options", TextList, Covered),
    field(
        "pros-and-cons-of-the-options",
        Entries(PROS_AND_CONS),
        Optional,
    ),
    field("decision-outcome", Map(DECISION_OUTCOME), Covered),
    field("more-information", Text, Optional),
];

/// Keys used by the YADR bare template that are not in the schema, with the
/// schema key that replaces them. The parser reads both.
pub(crate) const LEGACY_KEYS: &[(&str, &str)] = &[("good", "positive"), ("bad", "negative")];

/// The dotted path of the mapping that defines `key` (empty for the root),
/// searching the schema breadth-first. Option entries are written as
/// `pros-and-cons-of-the-options.<id>`.
pub(crate) fn locate(key: &str) -> Option<String> {
    let mut queue: Vec<(String, &'static [Field])> = vec![(String::new(), ROOT)];
    let mut index = 0;
    while let Some((path, fields)) = queue.get(index).cloned() {
        index += 1;
        if fields.iter().any(|f| f.key == key) {
            return Some(path);
        }
        for f in fields {
            match f.shape {
                Shape::Map(inner) => queue.push((join(&path, f.key), inner)),
                Shape::Entries(inner) => {
                    queue.push((join(&join(&path, f.key), "<id>"), inner));
                }
                Shape::Text | Shape::TextList => {}
            }
        }
    }
    None
}

/// What [`walk`] found at one place of a YADR document.
#[derive(Debug)]
pub(crate) enum Visit<'a> {
    /// A known key with its value.
    Value {
        /// Dotted path of the value, such as `decision-outcome.consequences`.
        path: String,
        /// The schema entry.
        field: &'static Field,
        /// The value.
        value: &'a YamlNode,
    },
    /// A key that the schema does not define.
    Unknown {
        /// Dotted path of the mapping that contains the key (empty for the
        /// root).
        parent: String,
        /// The key node.
        key: &'a YamlNode,
        /// The keys the mapping may contain.
        known: &'static [Field],
    },
    /// A required key that is absent or null.
    Missing {
        /// Dotted path of the mapping that should contain the key.
        parent: String,
        /// The schema entry.
        field: &'static Field,
        /// The mapping (or the null value standing for it).
        node: &'a YamlNode,
    },
}

/// Walks a YADR root mapping along the schema. Values of the wrong type are
/// reported as [`Visit::Value`] and not descended into.
pub(crate) fn walk<'a>(root: &'a YamlNode, visit: &mut dyn FnMut(Visit<'a>)) {
    walk_map(root, ROOT, "", visit);
}

fn join(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_owned()
    } else {
        format!("{parent}.{key}")
    }
}

fn walk_map<'a>(
    node: &'a YamlNode,
    fields: &'static [Field],
    path: &str,
    visit: &mut dyn FnMut(Visit<'a>),
) {
    let entries: &[(YamlNode, YamlNode)] = match node {
        YamlNode::Mapping { entries, .. } => entries,
        _ => &[],
    };
    for (key, value) in entries {
        let Some(field) = key
            .as_scalar()
            .and_then(|k| fields.iter().find(|f| f.key == k))
        else {
            visit(Visit::Unknown {
                parent: path.to_owned(),
                key,
                known: fields,
            });
            continue;
        };
        let child = join(path, field.key);
        visit(Visit::Value {
            path: child.clone(),
            field,
            value,
        });
        match (field.shape, value) {
            (Shape::Map(inner), YamlNode::Mapping { .. }) => walk_map(value, inner, &child, visit),
            (Shape::Entries(inner), YamlNode::Mapping { entries, .. }) => {
                for (id, entry) in entries {
                    let entry_path = join(&child, id.as_scalar().unwrap_or("?"));
                    if matches!(entry, YamlNode::Mapping { .. }) || entry.is_null() {
                        walk_map(entry, inner, &entry_path, visit);
                    }
                }
            }
            _ => {}
        }
    }
    for field in fields {
        let present = entries
            .iter()
            .any(|(k, v)| k.as_scalar() == Some(field.key) && !v.is_null());
        if field.presence != Presence::Optional && !present {
            visit(Visit::Missing {
                parent: path.to_owned(),
                field,
                node,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::metadata::KNOWN_FIELDS;

    /// Known metadata fields that the YADR schema does not have.
    const NOT_IN_YADR: &[&str] = &["type", "tags"];

    #[test]
    fn metadata_has_the_known_fields_except_the_intended_differences() {
        let mut expected: Vec<_> = KNOWN_FIELDS.iter().map(|field| field.name).collect();
        for name in NOT_IN_YADR {
            assert!(expected.contains(name), "`{name}` is no known field");
        }
        expected.retain(|name| !NOT_IN_YADR.contains(name));
        expected.sort_unstable();
        let mut keys: Vec<_> = METADATA.iter().map(|field| field.key).collect();
        keys.sort_unstable();
        assert_eq!(keys, expected);
        // Unlike in MADR, also the people are text, not text or a list, and the
        // schema does not require the form of a date.
        for field in METADATA {
            assert_eq!(field.shape, Text, "`{}`", field.key);
        }
    }
}
