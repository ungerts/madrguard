//! Hostile documents, file names and link targets, run through every rule.
//!
//! Every document is analyzed with every configuration and with every state of
//! knowledge about the project ([`Facts`]). [`exercise`] also does what the
//! front ends do with the result.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::{slice, thread};

use super::Linter;
use crate::config::Config;
use crate::diagnostics::{Fix, Location, Report, Severity, apply_fixes};
use crate::formats::InputFormat;
use crate::output::gitlab::GitlabReport;
use crate::output::sarif::SarifLog;
use crate::output::{AdrOutput, ReportOutput};
use crate::resources::{ResourceOutcome, ResourceResults};
use crate::rules::testing::{VALID_MADR, VALID_YADR, path, unreadable_yadr, yadr_config};
use crate::rules::{REGISTRY, Scope};
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// Rules that report nothing on any document below, with the reason.
const NOT_EXERCISED: &[(&str, &str)] = &[];

/// Texts that replace each part of a valid document.
const TEXTS: &[&str] = &[
    "",
    "\u{feff}",
    " \t ",
    "a \r\nb\t\r\n",
    "a \rb",
    "\0\u{1}\u{7f}\u{85}\u{2028}",
    "\u{202e}gnp.live\u{2066}\u{200b}\u{200d}\u{ad}",
    "e\u{301}\u{327}\u{489} İß",
    "👩\u{200d}👩\u{200d}👧 🚀",
    "---",
    "...",
    "```",
    "`<!--",
    "# \u{a0} #",
    "- a\n  + b\n\n    * c \n1) d",
    "| a | b |\n|---|\n| \\| [x](y \"z",
    "[a](#) [b](#%F0%9F%9A%80) [c](#Ünï-🚀) [d](<>) <a id=\"é\" name=🚀>",
    "[a](%) [b](%zz%2) [c](%C3%28.md#%ff) [d](%2e%2e%2f%2e%2e%2fx) [e](%00.md#é) [f](🚀.md?#%)",
    "[a](/é/🚀.png) ![b](/../x) [c](../../../../x) ![d](.) [e](/) [f](/etc/x#y)",
    "[a](C:\\x) [b](<\\\\s\\é>) [c](file:///x) [d](~/x) [e](é\\x) [f](x:) [g](//h) [h](:)",
    "<https://a.example/🚀> [b](https://%) [c](HTTP://[::1#x) [d](http:é) [e](https://e.example/?#) \
     [f](https://f.example) [g](https://g.example) [h](https://excluded.example/é)",
    "![[![a][é]][é]](x)\n\n[é]: <é.md#é> 'é",
];

/// The anchors of [`VALID_YADR`], so that a document stays readable when a part
/// that defines one is replaced.
const ANCHORS: &str = "---\nmore-information: [&known é, &postgresql é, &mongodb 🚀]\n";

/// YAML values that replace each part of a valid document. Those that refer to
/// `known` can only be read in a YADR document (see [`ANCHORS`]).
const YAML_VALUES: &[&str] = &[
    "~",
    "[]",
    "{}",
    "[[], {}, ~, '', [[é]]]",
    "{é: {🚀: [é]}, a: 1, a: 2}",
    "{'': '', ? [a] : b, ? {a: b} : c, ? ~ : d, good: 1, statsu: x, title: y}",
    "{<<: *known, <<: 1, *known : *known, link: *known}",
    "*known",
    "[*known, *known]",
    "&é,b x",
    "&🚀\u{301} \"é*🚀*\u{301}*\"",
    "[&x é, *x]",
    "&x [*x]",
    "&x {*x : *x}",
    "!!int 'é'",
    "!!binary é",
    "!<tag:a> é",
    "!é &é",
    "\"\\0\\x7f\\u202E\\U0010FFFF\\\n  é\"",
    "\"[é](x.md#y) \\u005Bz](é\\x2Emd)\"",
    "|-\n         é \t\n   \n        é",
    ">+\n        [é\n        é](é.md)\n\n\n",
    "0000-00-00",
    "2024-02-30",
    "9999-12-31",
    "0001-01-01",
    "2024-05-é",
    "99999999999999999999999999999999",
    "-0x7f",
    "1e999",
    ".nan",
    "+",
    "TRUE",
    "- é",
    "? é",
];

/// The parts of [`VALID_MADR`] that are replaced.
const MADR_PARTS: &[&str] = &[
    "accepted",
    "2024-05-01",
    "status: accepted\ndate: 2024-05-01",
    "---\n\n",
    "Use PostgreSQL for Persistence",
    "Context and Problem Statement",
    "Orders must survive a restart.",
    "* PostgreSQL\n* MongoDB",
    "MongoDB",
    "Chosen option: \"PostgreSQL\", because the team knows it well.",
    "PostgreSQL\", because",
    "because the team knows it well.",
    "Good, because no training is needed",
];

/// The parts of [`VALID_YADR`] that are replaced.
const YADR_PARTS: &[&str] = &[
    "\n  status: accepted\n  date: \"2024-05-01\"",
    "status",
    "accepted",
    "\"2024-05-01\"",
    "title",
    "Use PostgreSQL for Persistence",
    "Orders must survive a restart.",
    "durability",
    "\n  - &postgresql PostgreSQL\n  - &mongodb MongoDB",
    "&postgresql PostgreSQL",
    "&mongodb MongoDB",
    "\n  postgresql:\n    pros: [&known known by the team]\n    cons: []",
    "[&known known by the team]",
    "*postgresql",
    "the team knows it well",
    "\n    positive: [*known]\n    neutral: []",
];

/// Metadata for the rules that read it; `{}` is a hostile value.
const METADATA: &[&str] = &[
    "review-date: {}",
    "review-date: 2024-01-01\nlast-reviewed: {}",
    "review-date: 9999-12-31\nlast-reviewed: 0001-01-01\nstatus: {}",
    "tags: {}\ntype: {}\ndecision-makers: {}",
    "text: {}\nlist: {}\ndate: {}\ninteger: {}\nboolean: {}\nvalues: {}\né 🚀: {}",
];

/// File names next to the document in a listed directory.
const FILE_NAMES: &[&str] = &[
    "0001-é.md",
    "0003-gap.YML",
    "4294967294-last.md",
    "4294967295-limit.md",
    "4294967295-same.yaml",
    "4294967296-beyond.md",
    "0005-\u{202e}dm.exe\u{200b}.md",
    "0006- \t\0.markdown",
    "0007--🚀.yaml",
    "٠٠٠٨-digits.md",
    "🚀",
    "-.md",
    ".md",
    "9",
    "sub/0001-x.md",
];

/// What is known about the project of a document.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Facts {
    /// Only the path of the document.
    PathOnly,
    /// Not even that.
    UnknownPath,
    /// Everything that the rules ask for, and the date.
    Supplied,
}

fn configurations() -> Vec<(&'static str, Config)> {
    let policies = Config::from_toml_str(
        r#"
        [lint]
        fail_on = "info"
        [files]
        formats = ["madr", "yadr"]
        include = ["**/*.md", "**/*.yaml"]
        [links]
        exclude = ["https://excluded.example/"]
        [organization]
        number_width = 9
        start_numbers = [4294967295]
        ignore = []
        [style]
        list_marker = "consistent"
        [metadata]
        max_line_length = 20
        fields = [
            { name = "text", type = "text", required = true, values = ["é"] },
            { name = "list", type = "list", pattern = "é+", required = true },
            { name = "date", type = "date", required_when = { status = ["é", "accepted"] } },
            { name = "integer", type = "integer", required_when = { paths = ["docs/**"] } },
            { name = "boolean", type = "boolean", pattern = "[🚀-🚁]?" },
            { name = "values", values = ["é", "🚀"] },
            { name = "status", pattern = "\\p{Alphabetic}*" },
            { name = "é 🚀", required_when = { status = ["accepted"], paths = ["**/*.yaml"] } },
        ]
        "#,
    )
    .expect("valid configuration");
    let mut other = yadr_config();
    other.organization.number_width = 1;
    other.organization.require_contiguous_numbers = false;
    other.style.list_marker = crate::config::ListMarkerStyle::Plus;
    vec![
        ("the default configuration", Config::default()),
        ("YADR enabled", yadr_config()),
        ("policies and `consistent` markers", policies),
        ("other options", other),
    ]
}

/// Whole documents, in addition to the variations of a valid one.
fn whole_documents(format: InputFormat) -> Vec<String> {
    let deep = |levels: usize| "[".repeat(levels) + &"]".repeat(levels);
    let long = "é🚀 ".repeat(2000);
    match format {
        InputFormat::Madr => vec![
            String::new(),
            "---".into(),
            "---\n".into(),
            "---\n---".into(),
            "---\n: : :\n---\n".into(),
            "---\nkey: [unclosed\n---\n# T\n".into(),
            "---\n- a\n---\n# T\n".into(),
            "---\na: 1\n...\n---\nb: 2\n---\n".into(),
            "---\r\nstatus: é \t\r\ntext: |\r\n  é  \r\n---  \r\n# T  \r\n".into(),
            format!("---\nmore: {long}\n---\n# {long}\n\n[x](#{long})\n"),
            // The mapping is the first of at most 100 levels.
            format!("---\nx: {}\n---\n", deep(99)),
            format!("---\nx: {}\n---\n", deep(100)),
            "#\n\n##\n".into(),
            "* \n- \n+ \n".into(),
            "- - -\n+ * - a \n\t- b\n0. \n999999999) c\n".into(),
            "\r\n\r\n# T\r\n".into(),
            "```\nunterminated code \n- a".into(),
            "[x](<>) ![y]() [z](#) [w](../../../../x)".into(),
            "# Ünïcödé 🚀\n\n## Décision Outcome\n".into(),
            "é\n=\n\n🚀 \n-\n\n###### \n".into(),
            "## Decision Outcome\n\né\n\n* Chosen option: é\n\n# é\n\n# 🚀\n".into(),
            "## Décision Outcome\n\n# Consequences\n\n#### Confirmation\n\n## Context\n".into(),
            "## Pros and Cons of the Options\n\n### \u{a0}\n\n### é\n\n* \n\n## Context\n".into(),
            format!("{}x\n\n{}x", "> ".repeat(200), "* ".repeat(200)),
            format!("{}x{}", "![".repeat(200), "](y)".repeat(200)),
        ],
        InputFormat::Yadr => {
            let mut documents = unreadable_yadr("é [x](y) \u{202e}🚀");
            documents.extend([
                "\u{feff}".into(),
                "\u{feff}# é\n---\ntitle: é\n---\ntitle: [é\n".into(),
                "title: é\n---\ntitle: 🚀\n...\n---\n".into(),
                "%YAML 9.9\n---\ntitle: é\n".into(),
                "%TAG ! é\n---\n!x title: !x é\n".into(),
                "title: é\n\ttitle: é\n".into(),
                "é: 1\n🚀: 2\nté: 3\n? |\n  é\n: 4\nconfirmation: é\n".into(),
                // The root is the first of at most 100 levels.
                format!("title: {}\n", deep(99)),
                format!("title: {}\n", deep(100)),
                format!("title: {long}\n{long}: '{long}[x](y)'\n"),
                format!("title: &a é\ndecision-drivers: [{}]\n", "*a, ".repeat(500)),
                "a: &a [é]\nb: &b [*a, *a]\ntitle: *b\nmetadata: *a\n".into(),
            ]);
            // Mostly invalid YAML.
            documents.extend(TEXTS.iter().map(|text| format!("title: {text}\n")));
            documents
        }
    }
}

pub(super) fn documents(format: InputFormat) -> Vec<String> {
    let (valid, parts, line) = match format {
        InputFormat::Madr => (VALID_MADR.to_owned(), MADR_PARTS, "\n---\n\n"),
        InputFormat::Yadr => {
            let valid = VALID_YADR.replacen("---\n", ANCHORS, 1);
            (valid, YADR_PARTS, "\ntitle:")
        }
    };
    let mut documents = whole_documents(format);
    documents.push(valid.clone());
    for part in parts {
        assert!(valid.contains(part), "{part:?}");
        // A value that started on its own line needs a space after the colon.
        let space = if part.starts_with('\n') { " " } else { "" };
        let mut replace =
            |with: &str| documents.push(valid.replacen(part, &format!("{space}{with}"), 1));
        for text in TEXTS {
            match format {
                InputFormat::Madr => replace(text),
                InputFormat::Yadr => replace(&serde_json::to_string(text).expect("JSON")),
            }
        }
        // In MADR, YAML is only in the front matter.
        if format == InputFormat::Yadr || valid.find(part) < valid.find("\n---") {
            YAML_VALUES.iter().for_each(|value| replace(value));
        }
    }
    for metadata in METADATA {
        for value in YAML_VALUES {
            let indent = if format == InputFormat::Yadr {
                "  "
            } else {
                ""
            };
            let lines = format!("\n{metadata}").replace('\n', &format!("\n{indent}"));
            let with = format!("{}{line}", lines.replace("{}", value));
            documents.push(valid.replacen(line, &with, 1));
        }
    }
    // The same content with other line endings.
    let whole = whole_documents(format);
    for text in whole.iter().map(String::as_str).chain([valid.as_str()]) {
        documents.push(text.replace('\n', " \t\r\n"));
        documents.push(text.replace('\n', "\r"));
        documents.push(format!("\u{feff}{text}\0"));
    }
    documents
}

/// Supplies what `linter` asks for, with different answers.
fn supply(linter: &Linter, workspace: &mut Workspace) -> ResourceResults {
    let requirements = linter.requirements(workspace);
    for (index, file) in requirements.paths.into_iter().enumerate() {
        match index % 3 {
            0 => workspace.add_missing(file),
            1 => workspace.add_file(file),
            _ => {}
        }
    }
    for (index, file) in requirements.documents.into_iter().enumerate() {
        if index % 3 != 2 {
            let text = "# é\n\n# é\n\n<a name='🚀'>\n";
            workspace.add_supporting_document(SourceDocument::new(file, text));
        }
    }
    for directory in requirements.directories {
        for name in FILE_NAMES {
            workspace.add_file(directory.join(name).expect("path"));
        }
        workspace.mark_listed(directory);
    }
    workspace.set_today("9999-12-31".parse().expect("date"));

    let reason = "é \u{202e}🚀\n".to_owned();
    let outcomes = [
        ResourceOutcome::Invalid {
            reason: reason.clone(),
        },
        ResourceOutcome::Valid,
        ResourceOutcome::Unreachable {
            reason: reason.clone(),
        },
        ResourceOutcome::RateLimited,
        ResourceOutcome::PermissionDenied { status: u16::MAX },
        ResourceOutcome::Timeout,
        ResourceOutcome::NotChecked { reason },
    ];
    let mut results = ResourceResults::enabled();
    for (url, outcome) in requirements
        .urls
        .into_iter()
        .zip(outcomes.into_iter().cycle())
    {
        results.insert(url, outcome);
    }
    results
}

/// A location must be a readable part of a known document.
fn assert_location(workspace: &Workspace, location: &Location) {
    let Some(span) = location.span else { return };
    let source = workspace.source(&location.path).expect("known document");
    assert!(span.slice(source.text()).is_some(), "{location:?}");
    assert!(location.start <= location.end && location.start.is_some());
}

/// Analyzes documents of one directory with each linter and uses the results
/// like a front end. Returns the IDs of the rules with a finding.
fn exercise(
    linters: &[(&str, Linter)],
    format: InputFormat,
    texts: &[String],
    facts: Facts,
) -> BTreeSet<String> {
    let mut workspace = Workspace::new();
    for (index, text) in texts.iter().enumerate() {
        let file = path(&format!(
            "docs/adr/0001-é{index}.{}",
            format.extensions()[0]
        ));
        workspace.add_target(match facts {
            Facts::UnknownPath => SourceDocument::without_path(file, text.as_str()),
            _ => SourceDocument::new(file, text.as_str()),
        });
    }
    let mut resources = ResourceResults::disabled();
    let mut reported = BTreeSet::new();
    let mut last = Report::default();
    for (_, linter) in linters {
        if facts == Facts::Supplied {
            resources = supply(linter, &mut workspace);
        }
        // Also with the facts that `supply` left out.
        let _ = linter.requirements(&workspace);
        let report = linter.check_workspace(&workspace, &resources);
        assert_report(&workspace, linter, format, &report);
        reported.extend(report.diagnostics.iter().map(|d| d.rule_id.clone()));
        last = report;
    }
    // Slow, and the same for every configuration: one report is enough.
    if facts == Facts::Supplied {
        for json in [
            serde_json::to_string(&ReportOutput::new(&last, Severity::Info, 0)),
            serde_json::to_string(&SarifLog::new(&last, Severity::Info, 0)),
            serde_json::to_string(&GitlabReport::new(&last, &RelPath::root())),
        ] {
            json.expect("serializable");
        }
    }
    for document in workspace.target_documents() {
        serde_json::to_string(&AdrOutput::new(document.parsed)).expect("serializable");
    }
    reported
}

fn assert_report(workspace: &Workspace, linter: &Linter, format: InputFormat, report: &Report) {
    // Analyzed in the expected format, not rejected as unsupported.
    assert_eq!(report.failures, []);
    assert_eq!(report.documents_checked, workspace.targets().count());
    for file in workspace.targets() {
        assert_eq!(linter.format(workspace, file), Some(Ok(format)));
        let parsed = workspace.document(file).expect("document").parsed;
        assert_eq!(parsed.format, format);
    }

    let mut fixes: BTreeMap<&RelPath, Vec<&Fix>> = BTreeMap::new();
    for diagnostic in &report.diagnostics {
        assert_location(workspace, &diagnostic.location);
        for related in &diagnostic.related {
            assert_location(workspace, &related.location);
        }
        if let Some(fix) = &diagnostic.fix {
            let path = &diagnostic.location.path;
            fixes.entry(path).or_default().push(fix);
        }
    }
    for skipped in &report.skipped {
        assert_location(workspace, &skipped.location);
    }

    let mut fixed = Workspace::new();
    for (file, fixes) in fixes {
        let text = workspace.source(file).expect("document").text();
        let result = apply_fixes(text, fixes.iter().copied());
        // The rules report separate places, so no fix is lost.
        assert_eq!((result.applied, result.skipped), (fixes.len(), 0));
        assert_ne!(result.text, text);
        fixed.add_target(SourceDocument::new(file.clone(), result.text));
    }
    let _ = linter.check_workspace(&fixed, &ResourceResults::disabled());
}

/// Runs [`exercise`] on batches of documents, which is much faster than one by
/// one. After a panic, runs each of them alone, in order to name the document.
fn exercise_all(
    linters: &[(&str, Linter)],
    format: InputFormat,
    documents: &[String],
    facts: Facts,
) -> BTreeSet<String> {
    let run = |linters, texts| {
        let exercise = || exercise(linters, format, texts, facts);
        catch_unwind(AssertUnwindSafe(exercise)).ok()
    };
    let mut reported = BTreeSet::new();
    for texts in documents.chunks(60) {
        if let Some(rules) = run(linters, texts) {
            reported.extend(rules);
            continue;
        }
        for linter in linters {
            for text in texts {
                if run(slice::from_ref(linter), slice::from_ref(text)).is_none() {
                    let start: String = text.chars().take(1000).collect();
                    let name = linter.0;
                    panic!("see above; {format} document, {name}, {facts:?}: {start:?}");
                }
            }
        }
        panic!("see above; only with several {format} documents, {facts:?}: {texts:?}");
    }
    reported
}

/// Every rule has to report something, in every format that it supports. A
/// finding shows that the rule judged a document instead of returning early,
/// which "performed" does not: a rule that records nothing counts as performed.
#[test]
fn every_rule_runs_without_panicking_on_hostile_input() {
    let linters: Vec<(&str, Linter)> = configurations()
        .into_iter()
        .map(|(name, config)| (name, Linter::new(config).expect("valid configuration")))
        .collect();
    for (name, linter) in &linters {
        assert_eq!(linter.rules().len(), REGISTRY.len(), "{name}");
    }

    let facts = [Facts::PathOnly, Facts::UnknownPath, Facts::Supplied];

    let mut silent = BTreeSet::new();
    for &format in InputFormat::ALL {
        let documents = documents(format);
        let linters: Vec<_> = linters
            .iter()
            .filter(|(_, linter)| linter.config().files.enables(format))
            .cloned()
            .collect();
        // In parallel only to save time.
        let reported: BTreeSet<String> = thread::scope(|scope| {
            let (linters, documents) = (&linters, &documents);
            facts
                .map(|facts| scope.spawn(move || exercise_all(linters, format, documents, facts)))
                .into_iter()
                .flat_map(|thread| thread.join().unwrap_or_else(|e| resume_unwind(e)))
                .collect()
        });
        silent.extend(REGISTRY.iter().filter_map(|rule| {
            let expected = rule.scope() == Scope::Workspace || rule.meta.formats.includes(format);
            (expected && !reported.contains(rule.meta.id)).then_some((rule.meta.id, format))
        }));
    }
    let listed = |id: &str| NOT_EXERCISED.iter().any(|(listed, _)| *listed == id);
    silent.retain(|(id, _)| !listed(id));
    assert!(
        silent.is_empty(),
        "rules without a finding: {silent:?}; add a hostile document that they report"
    );
}
