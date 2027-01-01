//! States for every registered rule what it records when it finds nothing to
//! judge, and from where on it judges.
//!
//! A rule about elements that may be absent, such as a date or a list, is not
//! applicable without them. A rule that makes a statement about the whole
//! document, such as "at most one title", is always performed. This decides
//! whether `check` fails because every applicable check was skipped (ADR 0022).

use Recorded::{NotApplicable, Performed, Skipped};

use super::Analysis;
use super::rule_examples::Example;
use crate::formats::InputFormat;
use crate::rules::{REGISTRY, Rule, Scope};

/// What a run of a rule tells the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recorded {
    Performed,
    NotApplicable,
    Skipped,
}

impl Recorded {
    fn of(analysis: &Analysis) -> Self {
        if analysis.performed {
            Performed
        } else if analysis.all_skipped() {
            Skipped
        } else {
            NotApplicable
        }
    }
}

/// Inputs written like the examples of the rules. Those of workspace rules are
/// directory trees and belong to `madr`.
#[derive(Clone, Copy)]
struct Inputs {
    madr: &'static [&'static str],
    yadr: &'static [&'static str],
}

const fn madr(madr: &'static [&'static str]) -> Inputs {
    Inputs { madr, yadr: &[] }
}

const fn yadr(yadr: &'static [&'static str]) -> Inputs {
    Inputs { madr: &[], yadr }
}

const fn both(madr: &'static [&'static str], yadr: &'static [&'static str]) -> Inputs {
    Inputs { madr, yadr }
}

/// A rule, inputs without anything to judge for it, what it records for them,
/// and inputs just beyond the boundary, for which it is performed.
type Entry = (&'static str, Inputs, Recorded, Inputs);

const NONE: Inputs = both(&[], &[]);

/// Documents without the elements that most rules judge.
const EMPTY: Inputs = both(&["", "Text\n"], &["{}\n"]);

const NO_FRONT_MATTER: Inputs = madr(&["", "# T\n"]);

const TABLE: &[Entry] = &[
    ("MG101", EMPTY, Performed, NONE),
    ("MG102", EMPTY, Performed, NONE),
    ("MG103", EMPTY, Performed, NONE),
    ("MG104", EMPTY, Performed, NONE),
    (
        "MG105",
        madr(&["", "Text\n", "# T\n", "> ## Quoted\n"]),
        NotApplicable,
        madr(&["## A\n\nText\n", "## A\n"]),
    ),
    (
        "MG106",
        both(
            // The last two are left to MG105.
            &[
                "",
                "# T\n",
                "## Decision Outcome\n",
                "## Decision Outcome\n\n### Consequences\n",
            ],
            &["title: x\n", "decision-outcome:\n", "decision-outcome: x\n"],
        ),
        NotApplicable,
        both(
            &[
                "## Decision Outcome\n\nChosen option: A\n",
                "## Decision Outcome\n\nText\n",
            ],
            &["decision-outcome: {}\n"],
        ),
    ),
    (
        "MG107",
        madr(&["", "# T\n", "## Decision Outcome\n\nText\n"]),
        NotApplicable,
        madr(&["## Decision Outcome\n\nChosen option: A\n"]),
    ),
    (
        "MG108",
        both(
            &["", "# T\n", "## Decision Outcome\n\nText\n"],
            &["title: x\n", "decision-outcome: {}\n"],
        ),
        NotApplicable,
        both(
            &["## Decision Outcome\n\nChosen option: A\n"],
            &["decision-outcome: {chosen-option: {link: A}}\n"],
        ),
    ),
    ("MG109", madr(&["", "Text\n"]), Performed, NONE),
    (
        "MG110",
        // MG109 judges headings of level 1.
        madr(&["", "# T\n", "## Other\n", "# Context\n"]),
        NotApplicable,
        madr(&["## Context\n", "### Context\n"]),
    ),
    (
        "MG111",
        madr(&["", "# T\n", "## Decision Outcome\n"]),
        NotApplicable,
        madr(&[
            "## Decision Outcome\n\n### Consequences\n",
            "## Confirmation\n",
        ]),
    ),
    ("MG112", madr(&["", "Text\n", "## A\n"]), Performed, NONE),
    ("MG113", madr(&["", "Text\n", "## A\n"]), Performed, NONE),
    ("MG114", yadr(&["", "{}\n"]), Performed, NONE),
    (
        "MG115",
        yadr(&["{}\n"]),
        NotApplicable,
        yadr(&["title:\n", "foo: 1\n"]),
    ),
    (
        "MG116",
        yadr(&["{}\n", "title:\n", "foo: 1\n"]),
        NotApplicable,
        yadr(&["title: x\n", "metadata: {date: }\n"]),
    ),
    ("MG117", yadr(&["{}\n"]), Performed, NONE),
    (
        "MG201",
        NO_FRONT_MATTER,
        NotApplicable,
        madr(&["---\n---\n", "---\na: [\n---\n", "---\na: b\n"]),
    ),
    (
        "MG202",
        madr(&[
            "",
            "# T\n",
            "---\n---\n",
            "---\n# c\n---\n",
            "---\n{}\n---\n",
        ]),
        NotApplicable,
        madr(&["---\na: b\n---\n", "---\n- a: b\n---\n"]),
    ),
    (
        "MG203",
        madr(&["", "# T\n", "---\n---\n"]),
        NotApplicable,
        madr(&["---\n\n---\n", "---\na: [\n---\n"]),
    ),
    (
        "MG204",
        madr(&["", "# T\n", "---\n---\n"]),
        NotApplicable,
        madr(&["---\n\n---\n", "---\na: [\n---\n"]),
    ),
    (
        "MG205",
        madr(&[
            "",
            "# T\n",
            "---\n---\n",
            "---\n# c\n---\n",
            "---\n{}\n---\n",
        ]),
        NotApplicable,
        madr(&["---\na: b\n---\n", "---\na:\n---\n"]),
    ),
    (
        "MG206",
        both(
            &["", "# T\n", "---\n---\n", "---\n# c\n---\n"],
            &[
                "title: x\n",
                "metadata:\n",
                "metadata: {date: x}\n",
                "metadata: {review-date: []}\n",
            ],
        ),
        NotApplicable,
        // The front matter itself has to be a mapping.
        both(
            &["---\n{}\n---\n", "---\nfoo: x\n---\n", "---\n- a\n---\n"],
            &["metadata: {review-date: 2024-05-01}\n"],
        ),
    ),
    (
        "MG207",
        both(
            &[
                "# T\n",
                "---\nstatus: rejected\nreview-date: 2024-05-01\n---\n",
            ],
            &["title: x\n"],
        ),
        NotApplicable,
        both(
            &["---\nreview-date: 2024-09-01\n---\n"],
            &["metadata: {review-date: 2024-09-01}\n"],
        ),
    ),
    (
        "MG208",
        both(
            &["# T\n", "# with: name = \"team\"\n# T\n"],
            &["title: x\n"],
        ),
        NotApplicable,
        both(
            &["# with: name = \"team\", required = true\n# T\n"],
            &["# with: name = \"team\", required = true\ntitle: x\n"],
        ),
    ),
    (
        "MG209",
        both(
            &[
                "---\nteam: a\n---\n",
                "# with: name = \"team\", type = \"text\"\n# T\n",
                "# with: name = \"team\", type = \"text\"\n---\nteam:\n---\n",
            ],
            &["# with: name = \"team\", type = \"text\"\ntitle: x\n"],
        ),
        NotApplicable,
        both(
            &["# with: name = \"team\", type = \"text\"\n---\nteam: a\n---\n"],
            &["# with: name = \"team\", type = \"text\"\nmetadata: {team: a}\n"],
        ),
    ),
    (
        "MG301",
        both(&["# T\n", "<https://a.example/>\n"], &["title: x\n"]),
        NotApplicable,
        both(
            &["[x](images/overview.png)\n"],
            &["title: '[x](images/overview.png)'\n"],
        ),
    ),
    (
        "MG302",
        both(&["# T\n", "[x](images/overview.png)\n"], &["title: x\n"]),
        NotApplicable,
        madr(&["# T\n\n[x](#t)\n"]),
    ),
    (
        "MG303",
        both(&["# T\n", "[x](images/overview.png)\n"], &["title: x\n"]),
        NotApplicable,
        both(
            &["[x](/CONTRIBUTING.md)\n"],
            &["title: '[x](/CONTRIBUTING.md)'\n"],
        ),
    ),
    (
        "MG304",
        both(&["# T\n", "<https://a.example/>\n"], &["title: x\n"]),
        NotApplicable,
        both(&["[x](y.md)\n"], &["title: '[x](y.md)'\n"]),
    ),
    (
        "MG305",
        both(&["# T\n", "[x](y.md)\n"], &["title: x\n"]),
        NotApplicable,
        both(
            &["<https://www.postgresql.org/docs/>\n"],
            &["title: '[x](https://www.postgresql.org/docs/)'\n"],
        ),
    ),
    (
        "MG401",
        madr(&["", "# T\n", "1. a\n", "```\n- a\n```\n"]),
        NotApplicable,
        madr(&["* a\n", "1. - a\n"]),
    ),
    ("MG402", madr(&["", "---\na: b\n---\n"]), Performed, NONE),
    (
        "MG501",
        madr(&["adr/\n└── README.md", "adr/\n├── README.md\n└── x.png"]),
        NotApplicable,
        madr(&["adr/\n└── 0001-a.md", "adr/\n└── x.md"]),
    ),
    (
        "MG502",
        madr(&["adr/\n└── README.md", "adr/\n└── x.md"]),
        NotApplicable,
        madr(&["adr/\n└── 0001-a.md"]),
    ),
    (
        "MG503",
        madr(&["adr/\n└── README.md", "adr/\n└── x.md"]),
        NotApplicable,
        madr(&["adr/\n└── 0001-a.md"]),
    ),
    (
        "MG504",
        madr(&["adr/\n└── README.md", "adr/\n├── 0001-a.md\n└── x.md"]),
        NotApplicable,
        madr(&["adr/\n├── 0001-a.md\n└── 0002-b.md"]),
    ),
    (
        "MG505",
        madr(&["adr/\n└── README.md"]),
        NotApplicable,
        madr(&["adr/\n└── 0001-a.md", "adr/\n├── README.md\n└── x.png"]),
    ),
    (
        "MG601",
        both(
            &[
                "# T\n",
                "## Considered Options\n\n* A\n",
                "## Decision Outcome\n\nChosen option: A\n",
                "## Considered Options\n\nText\n\n## Decision Outcome\n\nChosen option: A\n",
            ],
            &[
                "title: x\n",
                "considered-options: [A]\n",
                "considered-options: A\ndecision-outcome: {chosen-option: {link: A}}\n",
                // Without punctuation, nothing is left to compare.
                "considered-options: [A]\ndecision-outcome: {chosen-option: {link: \"!!!\"}}\n",
            ],
        ),
        NotApplicable,
        both(
            &["## Considered Options\n\n* A\n\n## Decision Outcome\n\nChosen option: A\n"],
            &["considered-options: [A]\ndecision-outcome: {chosen-option: {link: A}}\n"],
        ),
    ),
    (
        "MG602",
        yadr(&[
            "title: x\n",
            "considered-options: [&a A]\n",
            "pros-and-cons-of-the-options: {a: }\n",
            // Like MG103 and MG601, which treat this as no options.
            "considered-options: A\npros-and-cons-of-the-options: {a: }\n",
            "considered-options: [&a A]\npros-and-cons-of-the-options: {}\n",
        ]),
        NotApplicable,
        yadr(&[
            "considered-options: [&a A]\npros-and-cons-of-the-options: {a: }\n",
            "considered-options: []\npros-and-cons-of-the-options: {a: }\n",
        ]),
    ),
];

fn recorded(rule: &Rule, format: InputFormat, text: &str) -> Recorded {
    let mut example = Example::in_format(format, rule.scope(), text);
    Recorded::of(&example.analyze(Some(rule.meta.id)))
}

/// Compares what the registered rules record with a table.
fn problems(table: &[Entry]) -> Vec<String> {
    let mut problems = Vec::new();
    for (id, ..) in table {
        if !REGISTRY.iter().any(|rule| rule.meta.id == *id) {
            problems.push(format!("{id}: unknown rule"));
        }
    }
    for rule in REGISTRY {
        let id = rule.meta.id;
        let entries: Vec<_> = table.iter().filter(|(rule, ..)| *rule == id).collect();
        let [(_, nothing, expected, judged)] = entries[..] else {
            problems.push(format!("{id}: {} entries instead of one", entries.len()));
            continue;
        };
        for (format, nothing, judged) in [
            (InputFormat::Madr, nothing.madr, judged.madr),
            (InputFormat::Yadr, nothing.yadr, judged.yadr),
        ] {
            let applies = match rule.scope() {
                Scope::Document => rule.meta.formats.includes(format),
                Scope::Workspace => format == InputFormat::Madr,
            };
            if applies == nothing.is_empty() {
                problems.push(format!("{id}: wrong formats, see {format}"));
            }
            let nothing = nothing.iter().map(|text| (text, *expected));
            for (text, expected) in nothing.chain(judged.iter().map(|text| (text, Performed))) {
                let actual = recorded(rule, format, text);
                if actual != expected {
                    problems.push(format!("{id}: {actual:?}, not {expected:?}: {text:?}"));
                }
            }
        }
        if *expected == NotApplicable && judged.madr.is_empty() && judged.yadr.is_empty() {
            problems.push(format!("{id}: no input that is judged"));
        }
    }
    problems
}

#[test]
fn every_rule_states_what_it_records_without_anything_to_judge() {
    let problems = problems(TABLE);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// So a new rule cannot be registered without an entry.
#[test]
fn missing_and_wrong_entries_are_found() {
    let (_, without_last) = TABLE.split_last().expect("entries");
    assert_eq!(problems(without_last), ["MG602: 0 entries instead of one"]);
    let mut wrong = TABLE.to_vec();
    wrong[0].2 = NotApplicable;
    assert!(problems(&wrong).len() > 1);
}

/// Unknown is not absent: MG201 reports why the front matter cannot be read,
/// and rules that need its content skip it, as MG208 and MG209 do.
#[test]
fn unreadable_front_matter_is_skipped() {
    let unterminated = "---\nstatus: accepted\n\n# T\n";
    let invalid = "---\nstatus: [\n---\n\n# T\n";
    for rule in REGISTRY {
        let expected = match rule.meta.id {
            "MG202" | "MG205" | "MG206" | "MG207" => [Skipped, Skipped],
            // The lines of invalid YAML are known.
            "MG203" | "MG204" => [Skipped, Performed],
            "MG201" => [Performed, Performed],
            _ => continue,
        };
        let actual = [unterminated, invalid].map(|t| recorded(rule, InputFormat::Madr, t));
        assert_eq!(actual, expected, "{}", rule.meta.id);
    }
}
