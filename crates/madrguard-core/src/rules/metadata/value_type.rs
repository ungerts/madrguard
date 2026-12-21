use super::root;
use crate::diagnostics::Severity;
use crate::formats::yaml::YamlNode;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG206",
        name: "metadata-value-type",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "MADR metadata values must have the expected types",
        description: "Checks the MADR 4 metadata fields when present: the front matter must be a mapping; `status` and `type` must be text; `date` must be a calendar date written as `YYYY-MM-DD`; `decision-makers`, `consulted`, `informed` and `tags` must be text or a list of texts. All fields are optional and unknown keys are allowed. Empty values are left to MG205.",
        rationale: "Tools that index ADRs rely on metadata having a predictable shape.",
        valid_example: "---\nstatus: accepted\ndate: 2024-05-01\ndecision-makers: [Alice, Bob]\n---",
        invalid_example: "---\nstatus: [accepted]\ndate: 01.05.2024\ndecision-makers: {lead: Alice}\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(root) = root(ctx) else { return };
    let YamlNode::Mapping { entries, .. } = root else {
        sink.report(
            ctx.finding(
                root.span(),
                format!(
                    "front matter must be a mapping of keys to values, found a {}",
                    root.type_name()
                ),
            )
            .help("write metadata as `key: value` lines"),
        );
        return;
    };
    for (key, value) in entries {
        let Some(name) = key.as_scalar() else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        let problem = match name {
            "status" | "type" => (!is_text(value))
                .then(|| format!("`{name}` must be text, found a {}", value.type_name())),
            "date" => match value.as_scalar() {
                Some(date) if is_iso_date(date.trim()) => None,
                Some(date) => Some(format!(
                    "`date` must be a date in the form YYYY-MM-DD, found `{date}`"
                )),
                None => Some(format!(
                    "`date` must be a date in the form YYYY-MM-DD, found a {}",
                    value.type_name()
                )),
            },
            "decision-makers" | "consulted" | "informed" | "tags" => match value {
                YamlNode::Sequence { items, .. } => {
                    items.iter().find(|item| !is_text(item)).map(|item| {
                        format!(
                            "`{name}` must be a list of texts, found an item that is a {}",
                            item.type_name()
                        )
                    })
                }
                _ if is_text(value) => None,
                _ => Some(format!(
                    "`{name}` must be text or a list of texts, found a {}",
                    value.type_name()
                )),
            },
            _ => None,
        };
        if let Some(message) = problem {
            sink.report(ctx.finding(value.span(), message));
        }
    }
}

fn is_text(node: &YamlNode) -> bool {
    matches!(node, YamlNode::Scalar { .. }) && !node.is_null()
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |r: std::ops::Range<usize>| {
        s.get(r)
            .filter(|p| p.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|p| p.parse::<u32>().ok())
    };
    let (Some(year), Some(month), Some(day)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::is_iso_date;
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG206", VALID_MADR).is_empty());
        let text = "---\nstatus: superseded by ADR-0005\ndate: '2024-02-29'\ndecision-makers: Alice, Bob\ntags:\n  - db\ncustom: {any: thing}\n---\n# T\n";
        assert!(run("MG206", text).is_empty());
    }

    #[test]
    fn wrong_types() {
        let text = "---\nstatus: [accepted]\ndate: 01.05.2024\ndecision-makers: {lead: Alice}\ntags: [a, [b]]\n---\n# T\n";
        let d = run("MG206", text);
        assert_eq!(positions(&d), vec![(2, 9), (3, 7), (4, 18), (5, 7)]);
    }

    #[test]
    fn template_placeholder_date_is_reported() {
        let d = run(
            "MG206",
            "---\ndate: {YYYY-MM-DD when the decision was last updated}\n---\n# T\n",
        );
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn root_must_be_mapping() {
        assert_eq!(run("MG206", "---\n- a\n- b\n---\n# T\n").len(), 1);
    }

    #[test]
    fn calendar_dates() {
        assert!(is_iso_date("2024-02-29"));
        assert!(!is_iso_date("2023-02-29"));
        assert!(!is_iso_date("2024-13-01"));
        assert!(!is_iso_date("2024-1-01"));
    }
}
