//! Checks that the fixes of the rules for Markdown style and for whitespace in
//! the front matter never change the structure of a document or a value of the
//! front matter, whichever of them are applied.

use std::collections::BTreeMap;
use std::panic::resume_unwind;
use std::{slice, thread};

use super::Linter;
use super::hostile_input::documents;
use crate::config::{Config, ListMarkerStyle};
use crate::diagnostics::{Diagnostic, Fix, apply_fixes};
use crate::formats::InputFormat;
use crate::formats::madr::frontmatter::{self, FrontMatterScan};
use crate::formats::madr::structure::{Lists, structure};
use crate::formats::madr::{ListItem, ListMarker};
use crate::formats::yaml;
use crate::resources::ResourceResults;
use crate::rules::testing::{VALID_MADR, path};
use crate::source::SourceDocument;
use crate::workspace::Workspace;

const LIST_MARKER: &str = "MG401";
const TRAILING_WHITESPACE: &str = "MG402";
const FRONT_MATTER_WHITESPACE: &str = "MG203";

const STYLES: [ListMarkerStyle; 4] = [
    ListMarkerStyle::Asterisk,
    ListMarkerStyle::Dash,
    ListMarkerStyle::Plus,
    ListMarkerStyle::Consistent,
];

/// Parts of the documents that [`combinations`] returns.
const FRAGMENTS: &[&str] = &[
    "+ ",
    "- ",
    "* ",
    "+",
    "***",
    "---",
    "-|-",
    "a|b\n",
    "[ ]",
    "[a]",
    "\n\n[a]: b\n",
    "# ",
    "#",
    "> ",
    "```\n",
    "<pre>",
    "\\",
    "a",
    "\na",
    "\n  ",
    "\n\n",
    "a\r",
    "\n-",
    " ",
    "  ",
    "\t",
    "\r\n",
    "\u{b}",
    "\u{2028}",
];

/// Combinations of more than three fragments that need special treatment.
const LONGER: &[&str] = &[
    "+ * -",
    "- a\n\n+ * -\n- + *\n\n+ b\n",
    "- a\n- b\n- * +\n- c\n",
    "> 1. + * -\n>    + b\n",
    "a|b\n+ -|-\n",
    "> a|b\n> + |-\t\n",
    "- \n\t- - *\n",
    "* a\n   - b\n\t- c\n",
    "f\r\t\n-",
    "f\r \r \n> - \r \n",
    "# T #\t\n",
    "# [a]\t\n\n[a]: b\n",
    "- a \n\n+ b \n\n  c\\ \n  d\t\n* [x] ",
    "- a\n\t- b\n\t\t+ * -\n\t1. c\n\n\t   + d\n",
    ">\t- a\n>\t \t- b\r\n> \t+ c\r>\t  1) d\n>\t2) - e",
    "[^1]: - a\n\t- b\n\n\t  + c\n\t\t- - d\n",
];

/// All sequences of three fragments, and [`LONGER`].
fn combinations() -> Vec<String> {
    let mut texts: Vec<String> = LONGER.iter().map(|&text| text.to_owned()).collect();
    for a in FRAGMENTS {
        for b in FRAGMENTS {
            texts.extend(FRAGMENTS.iter().map(|c| format!("{a}{b}{c}")));
        }
    }
    texts
}

/// Lists with items after tabs that belong partly to the indentation of the
/// enclosing element.
fn tab_lists() -> Vec<String> {
    let mut texts = Vec::new();
    for outer in ["- a", "+", "10. a", "> - a", "- > a", "[^1]: * a", "é"] {
        for line_end in ["\n", "\r", "\r\n", "\n\n", "\n>", "\n> "] {
            for indent in ["\t", " \t", "  \t", "\t ", "\t\t", ">\t", "   >\t"] {
                for item in ["- b", "* b\n\t- c", "1) b", "-", "+\t- b"] {
                    texts.push(format!("{outer}{line_end}{indent}{item}"));
                }
            }
        }
    }
    texts
}

/// Front matter with whitespace at a line end, between a beginning and the next
/// line.
fn front_matters() -> Vec<String> {
    const BEGINNINGS: &[&str] = &[
        "",
        "a:",
        "a: x",
        "a: x\\",
        "a: x\r",
        "a: 'x",
        "a: 'x\\",
        "a: \"x",
        "a: \"x\\",
        "a: \"x\\\\",
        "a: \"x\\\\\\",
        "a: \"x\\\r",
        "a: \"x\\\n",
        "a: \"x\\ \n\\",
        "b: 1\ra: \"x\\",
        "b: 1\ra: |\n  x",
        "a: |",
        "a: |+",
        "a: |2-",
        "a: >\n  x",
        "a: |+\n  x\n",
        "a: |+\n   x\n  ",
        "a: |\n\n  x\n\n\n",
        "- - >+\n    x\n   ",
        "a: [x",
        "a: [\"x\\",
        "{x: y,",
        "? x",
        "? \"x\\",
        "-",
        "&k \"x\\",
        "a: &k",
        "a: !t",
        "a: !",
        "# \"\\",
        "a: x # c",
        "b: 1\n--- |\n  x",
        "b: 1\n--- \"x\\",
        "b: 1\r...\r---\ra: \"x\\",
        "%YAML 1.2",
        "a: x\0",
        "a: \"\u{feff}\\",
        "a: x\u{85}",
        "a: \"x\u{2028}\\",
        "b: |\n  y \na: [\"x\\",
    ];
    const NEXT: &[&str] = &[
        "",
        "  y",
        "  y\"",
        "y\"",
        "  y'",
        "  y]",
        "  \"y\\ \n  z\"]",
        "  y: z}",
        "b: \"c\"",
        ": c",
        "- c",
        "\n  y\"",
        "  \n  y\"",
        "\t\n  y\"",
        "\r  y\"",
        "\t",
        "    y\n   \n\t\nc: d",
        "  # c",
        "...\rx",
    ];
    let mut texts = Vec::new();
    for beginning in BEGINNINGS {
        for whitespace in [" ", "\t "] {
            for line_end in ["\n", "\r\n", "\r\r\n"] {
                texts.extend(NEXT.iter().map(|next| {
                    format!("---\n{beginning}{whitespace}{line_end}{next}{line_end}---\n- a \n")
                }));
            }
        }
    }
    texts
}

fn texts() -> Vec<String> {
    let mut texts = documents(InputFormat::Madr);
    texts.extend(combinations());
    texts.extend(tab_lists());
    texts
}

fn linter(style: ListMarkerStyle) -> Linter {
    let mut config = Config::default();
    config.lint.select = [LIST_MARKER, TRAILING_WHITESPACE, FRONT_MATTER_WHITESPACE]
        .map(Into::into)
        .into();
    config.style.list_marker = style;
    Linter::new(config).expect("valid configuration")
}

/// The findings in each text.
fn lint(linter: &Linter, texts: &[String]) -> Vec<Vec<Diagnostic>> {
    let mut workspace = Workspace::new();
    let paths: Vec<_> = (0..texts.len())
        .map(|index| path(&format!("{index:04}-x.md")))
        .collect();
    for (path, text) in paths.iter().zip(texts) {
        workspace.add_target(SourceDocument::new(path.clone(), text.as_str()));
    }
    let mut findings: BTreeMap<_, Vec<Diagnostic>> = BTreeMap::new();
    for found in linter
        .check_workspace(&workspace, &ResourceResults::disabled())
        .diagnostics
    {
        let path = found.location.path.clone();
        findings.entry(path).or_default().push(found);
    }
    paths
        .iter()
        .map(|path| findings.remove(path).unwrap_or_default())
        .collect()
}

/// Which of `count` fixes to apply: every subset of a few fixes; otherwise all,
/// each one alone, all but one, and every other one.
fn subsets(count: usize) -> Vec<Vec<bool>> {
    let choose = |chosen: &dyn Fn(usize) -> bool| (0..count).map(chosen).collect::<Vec<_>>();
    if count <= 4 {
        return (1..1 << count)
            .map(|subset: usize| choose(&|i| subset >> i & 1 == 1))
            .collect();
    }
    let mut subsets = vec![
        choose(&|_| true),
        choose(&|i| i % 2 == 0),
        choose(&|i| i % 2 == 1),
    ];
    // The hostile documents contain hundreds of similar fixes.
    for one in (0..count).step_by(count.div_ceil(20)) {
        subsets.push(choose(&|i| i == one));
        subsets.push(choose(&|i| i != one));
    }
    subsets
}

/// What the front matter means; empty without one. If its YAML is invalid, the
/// last item is the error.
fn front_matter(text: &str) -> Vec<String> {
    match frontmatter::scan(text) {
        FrontMatterScan::Present { front_matter, .. } => {
            yaml::events(front_matter.content_span.slice(text).expect("in the text"))
        }
        _ => Vec::new(),
    }
}

/// Applies subsets of the fixes in `findings`. Returns the text with all fixes.
fn assert_structure_is_kept(text: &str, style: ListMarkerStyle, findings: &[Diagnostic]) -> String {
    let fixes: Vec<(&str, &Fix)> = findings
        .iter()
        .filter_map(|d| Some((d.rule_id.as_str(), d.fix.as_ref()?)))
        .collect();
    if fixes.is_empty() {
        return text.to_owned();
    }
    let exact = structure(text, Lists::Exact);
    let joined = structure(text, Lists::Joined);
    let mut values = front_matter(text);
    let invalid = values.pop_if(|last| last.starts_with("error")).is_some();
    let apply = |chosen: &[(&str, &Fix)]| {
        let fixed = apply_fixes(text, chosen.iter().map(|(_, fix)| *fix));
        assert_eq!(fixed.skipped, 0, "{text:?}");
        fixed.text
    };
    for subset in subsets(fixes.len()) {
        let chosen: Vec<_> = fixes
            .iter()
            .zip(subset)
            .filter_map(|(fix, chosen)| chosen.then_some(*fix))
            .collect();
        let fixed = apply(&chosen);
        // A new marker joins its item with an adjacent list or, if the other
        // items keep theirs, separates it from its own.
        let (lists, before) = if chosen.iter().any(|(rule, _)| *rule == LIST_MARKER) {
            (Lists::Joined, &joined)
        } else {
            (Lists::Exact, &exact)
        };
        let after = structure(&fixed, lists);
        assert!(
            *before == after,
            "{style:?}: {text:?} became {fixed:?}\n{before}\nbecame\n{after}"
        );
        // If the YAML is invalid, this applies to everything before the error.
        let mut values_after = front_matter(&fixed);
        if invalid {
            values_after.truncate(values.len());
        }
        assert_eq!(values, values_after, "{text:?} became {fixed:?}");
    }

    // With all fixes, lists are only joined.
    let fixed = apply(&fixes);
    let mut lists = BTreeMap::new();
    for (before, after) in list_of_each_item(text).zip(list_of_each_item(&fixed)) {
        let split = *lists.entry(before).or_insert(after) != after;
        assert!(!split, "{style:?}: a list in {text:?} is split: {fixed:?}");
    }
    fixed
}

fn list_of_each_item(text: &str) -> impl Iterator<Item = usize> {
    list_items(text).into_iter().map(|item| item.list)
}

/// Returns how many findings with and without a fix there were.
fn check(texts: &[String], style: ListMarkerStyle) -> (usize, usize) {
    let linter = linter(style);
    let (mut fixable, mut others) = (0, 0);
    for texts in texts.chunks(500) {
        let mut fixed = Vec::new();
        for (text, findings) in texts.iter().zip(lint(&linter, texts)) {
            let with_fix = findings.iter().filter(|d| d.fix.is_some()).count();
            fixable += with_fix;
            others += findings.len() - with_fix;
            fixed.push(assert_structure_is_kept(text, style, &findings));
        }
        // Another pass, as with `check --fix`, finds nothing more to fix, except
        // in unusual front matter: whitespace can come to the end of a line, and
        // invalid YAML can become valid.
        for (text, findings) in fixed.iter().zip(lint(&linter, &fixed)) {
            let mut text = text.clone();
            let mut findings = findings;
            for pass in 2.. {
                findings.retain(|d| d.fix.is_some());
                if findings.is_empty() {
                    break;
                }
                let expected = findings
                    .iter()
                    .all(|d| d.rule_id == FRONT_MATTER_WHITESPACE);
                assert!(expected && pass < 4, "{style:?}: {text:?} in pass {pass}");
                text = assert_structure_is_kept(&text, style, &findings);
                findings = lint(&linter, slice::from_ref(&text)).remove(0);
            }
        }
    }
    (fixable, others)
}

fn list_items(text: &str) -> Vec<ListItem> {
    let parsed = crate::formats::madr::parse(&SourceDocument::new(path("0001-x.md"), text));
    parsed.markdown().expect("Markdown").list_items.clone()
}

/// Replaces tabs with spaces up to the next tab stop, which keeps the structure.
/// Returns also the new offset of each byte.
fn expand_tabs(text: &str) -> (String, Vec<usize>) {
    let mut expanded = String::new();
    let mut offsets = Vec::new();
    let mut line_start = 0;
    for c in text.chars() {
        offsets.extend((0..c.len_utf8()).map(|byte| expanded.len() + byte));
        if c == '\t' {
            let width = 4 - (expanded.len() - line_start) % 4;
            expanded.extend(std::iter::repeat_n(' ', width));
        } else {
            expanded.push(c);
        }
        if matches!(c, '\r' | '\n') {
            line_start = expanded.len();
        }
    }
    (expanded, offsets)
}

/// The parser reports markers precisely if there are no tabs, so the markers
/// must be the same ones after replacing the tabs with spaces.
#[test]
fn every_marker_is_located() {
    let mut compared = 0;
    for text in &texts() {
        let items = list_items(text);
        let mut lists = BTreeMap::new();
        let mut end = 0;
        for item in &items {
            let marker = item.marker_span.slice(text).expect("in the text");
            let matches = match item.marker {
                ListMarker::Bullet(c) => marker == c.to_string(),
                ListMarker::Ordered => {
                    let digits = marker.strip_suffix(['.', ')']).unwrap_or_default();
                    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                }
                ListMarker::Unknown => false,
            };
            assert!(matches, "{text:?}: {item:?}");
            // Each marker belongs to one item, and items of a list have the same.
            assert!(end <= item.marker_span.start, "{text:?}: {item:?}");
            end = item.marker_span.end;
            assert_eq!(*lists.entry(item.list).or_insert(item.marker), item.marker);
            // Nothing but the indentation precedes the marker in the item.
            let indent = &text[item.span.start..item.marker_span.start];
            assert_eq!(indent.trim_matches([' ', '\t']), "", "{text:?}: {item:?}");
        }
        if items.is_empty() || !text.contains('\t') {
            continue;
        }
        let (expanded, offsets) = expand_tabs(text);
        let expected = list_items(&expanded);
        // Rarely, the parser treats a tab differently (see the rule MG402).
        if expected.len() == items.len() {
            compared += 1;
            for (item, expected) in items.iter().zip(expected) {
                let start = offsets[item.marker_span.start];
                assert_eq!(start, expected.marker_span.start, "{text:?}: {item:?}");
            }
        }
    }
    assert!(compared > 1000, "{compared}");
}

#[test]
fn fixes_keep_the_structure() {
    let texts = texts();
    // In parallel only to save time.
    thread::scope(|scope| {
        let texts = &texts;
        let threads = STYLES.map(|style| scope.spawn(move || check(texts, style)));
        for thread in threads {
            let (fixable, others) = thread.join().unwrap_or_else(|e| resume_unwind(e));
            assert!(fixable > 1000 && others > 10, "{fixable}, {others}");
        }
    });
}

#[test]
fn fixes_keep_the_front_matter() {
    // The hostile documents are part of the other test.
    let texts = front_matters();
    // In parallel only to save time.
    thread::scope(|scope| {
        let threads: Vec<_> = texts
            .chunks(texts.len().div_ceil(4))
            .map(|texts| scope.spawn(|| check(texts, ListMarkerStyle::Asterisk)))
            .collect();
        let (mut fixable, mut others) = (0, 0);
        for thread in threads {
            let found = thread.join().unwrap_or_else(|e| resume_unwind(e));
            fixable += found.0;
            others += found.1;
        }
        assert!(fixable > 1000 && others > 1000, "{fixable}, {others}");
    });
}

#[test]
fn ordinary_documents_keep_every_fix() {
    let lists = "- a\n- b \n  - c\n    + d\n\n  text  \n  more\t\n+ [ ] e\n+ [x] f \n\n\
                 1. g\n   - h\n2. i \n\n> - j \n> - k\n\n- \n- `l` \n\n    m \n\n\
                 | a | b | \n|---|---| \n| c | d |\t\n\n---\n\nn\n- o\n- **p** \n";
    for text in [VALID_MADR.replace('*', "-"), lists.to_owned()] {
        for text in [text.replace('\n', "\r\n"), text.replace('\n', " \n"), text] {
            for style in STYLES {
                let findings = lint(&linter(style), slice::from_ref(&text)).remove(0);
                assert!(findings.iter().all(|d| d.fix.is_some()), "{findings:?}");
                let fixed = assert_structure_is_kept(&text, style, &findings);
                let left = lint(&linter(style), &[fixed]).remove(0);
                assert!(left.is_empty(), "{left:?}");
            }
        }
    }
}
