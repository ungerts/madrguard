//! The known metadata fields, and conversion of YAML metadata (MADR front
//! matter, the YADR `metadata` mapping) into the model.

use crate::formats::yaml::YamlNode;
use crate::model::Metadata;
use crate::source::Spanned;

/// What the value of a metadata field must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKind {
    /// Text.
    Text,
    /// A calendar date written as `YYYY-MM-DD`.
    Date,
    /// Text or a list of texts.
    TextOrList,
}

/// A known metadata field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KnownField {
    /// The key in the document.
    pub name: &'static str,
    /// Expected value.
    pub kind: FieldKind,
    /// Whether madrguard defines the field, not MADR or YADR. Its `kind` then
    /// applies to every format.
    pub extension: bool,
}

const fn field(name: &'static str, kind: FieldKind) -> KnownField {
    KnownField {
        name,
        kind,
        extension: false,
    }
}

const fn extension(name: &'static str, kind: FieldKind) -> KnownField {
    KnownField {
        name,
        kind,
        extension: true,
    }
}

/// The metadata fields of MADR 4 and the madrguard extensions `review-date`
/// and `last-reviewed`. YADR has a schema of its own (`yadr::schema`) for the
/// fields that are no extensions; a test there states the differences.
pub(crate) const KNOWN_FIELDS: &[KnownField] = &[
    field("status", FieldKind::Text),
    field("date", FieldKind::Date),
    extension("review-date", FieldKind::Date),
    extension("last-reviewed", FieldKind::Date),
    field("decision-makers", FieldKind::TextOrList),
    field("consulted", FieldKind::TextOrList),
    field("informed", FieldKind::TextOrList),
    field("type", FieldKind::Text),
    field("tags", FieldKind::TextOrList),
];

/// Reads the known metadata keys of a YAML mapping. People may be given as
/// a sequence or as a comma-separated string.
pub(crate) fn metadata_from_yaml(root: &YamlNode) -> Metadata {
    let scalar = |key: &str| {
        root.get(key).and_then(|n| {
            n.as_scalar()
                .map(|v| Spanned::new(v.trim().to_owned(), n.span()))
        })
    };
    let present = |key: &str| {
        root.get(key)
            .filter(|n| !n.is_null())
            .and_then(|_| scalar(key))
    };
    let list = |key: &str| -> Vec<Spanned<String>> {
        match root.get(key) {
            Some(YamlNode::Sequence { items, .. }) => items
                .iter()
                .filter_map(|n| {
                    n.as_scalar()
                        .map(|v| Spanned::new(v.trim().to_owned(), n.span()))
                })
                .collect(),
            Some(node) => node
                .as_scalar()
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| Spanned::new(s.to_owned(), node.span()))
                        .collect()
                })
                .unwrap_or_default(),
            None => Vec::new(),
        }
    };
    Metadata {
        status: scalar("status"),
        date: scalar("date"),
        review_date: present("review-date"),
        last_reviewed: present("last-reviewed"),
        decision_makers: list("decision-makers"),
        consulted: list("consulted"),
        informed: list("informed"),
        decision_type: scalar("type"),
        tags: list("tags"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::formats::yaml;

    fn serialized(metadata: &Metadata) -> Value {
        serde_json::to_value(metadata).expect("JSON")
    }

    /// The name of a field in the model.
    fn model_name(field: &KnownField) -> String {
        match field.name {
            "type" => "decision_type".to_owned(), // `type` is a Rust keyword
            name => name.replace('-', "_"),
        }
    }

    #[test]
    fn model_has_exactly_the_known_fields() {
        let expected: serde_json::Map<_, _> = KNOWN_FIELDS
            .iter()
            .map(|field| {
                let absent = match field.kind {
                    FieldKind::Text | FieldKind::Date => Value::Null,
                    FieldKind::TextOrList => json!([]),
                };
                (model_name(field), absent)
            })
            .collect();
        assert_eq!(expected.len(), KNOWN_FIELDS.len(), "duplicate field");
        assert_eq!(serialized(&Metadata::default()), Value::Object(expected));
    }

    #[test]
    fn reader_reads_every_known_field() {
        for field in KNOWN_FIELDS {
            let document = yaml::parse(&format!("{}: 2024-05-01", field.name), 0);
            let metadata = serialized(&metadata_from_yaml(&document.root.expect("root")));
            let value = &metadata[model_name(field)];
            let value = match field.kind {
                FieldKind::Text | FieldKind::Date => value,
                FieldKind::TextOrList => &value[0],
            };
            assert_eq!(value["value"], "2024-05-01", "`{}` is not read", field.name);
        }
    }
}
