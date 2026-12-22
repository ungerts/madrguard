//! Conversion of YAML metadata (MADR front matter, the YADR `metadata`
//! mapping) into the model.

use crate::formats::yaml::YamlNode;
use crate::model::Metadata;
use crate::source::Spanned;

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
