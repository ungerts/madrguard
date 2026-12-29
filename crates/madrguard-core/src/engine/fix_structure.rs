//! Checks that the fixes of the style rules never change the structure of a
//! Markdown document, whichever of them are applied.

use std::collections::BTreeMap;
use std::panic::resume_unwind;
use std::thread;

use super::Linter;
use super::hostile_input::documents;
use crate::config::{Config, ListMarkerStyle};
use crate::diagnostics::{Diagnostic, Fix, apply_fixes};
use crate::formats::InputFormat;
use crate::formats::madr::structure::{Lists, structure};
use crate::resources::ResourceResults;
use crate::rules::testing::{VALID_MADR, path};
use crate::source::SourceDocument;
use crate::workspace::Workspace;

const LIST_MARKER: &str = "MG401";
const TRAILING_WHITESPACE: &str = "MG402";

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

fn linter(style: ListMarkerStyle) -> Linter {
    let mut config = Config::default();
    config.lint.select = vec![LIST_MARKER.into(), TRAILING_WHITESPACE.into()];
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
    let document = SourceDocument::new(path("0001-x.md"), text);
    let parsed = crate::formats::madr::parse(&document);
    let items = &parsed.markdown().expect("Markdown").list_items;
    let lists: Vec<usize> = items.iter().map(|item| item.list).collect();
    lists.into_iter()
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
        // Another pass, as with `check --fix`, finds nothing more to fix.
        for (text, findings) in fixed.iter().zip(lint(&linter, &fixed)) {
            let done = findings.iter().all(|d| d.fix.is_none());
            assert!(done, "{style:?}: {text:?} can be fixed again");
        }
    }
    (fixable, others)
}

#[test]
fn fixes_keep_the_structure() {
    let mut texts = documents(InputFormat::Madr);
    texts.extend(combinations());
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
fn ordinary_documents_keep_every_fix() {
    let lists = "- a\n- b \n  - c\n    + d\n\n  text  \n  more\t\n+ [ ] e\n+ [x] f \n\n\
                 1. g\n   - h\n2. i \n\n> - j \n> - k\n\n- \n- `l` \n\n    m \n\n\
                 | a | b | \n|---|---| \n| c | d |\t\n\n---\n\nn\n- o\n- **p** \n";
    for text in [VALID_MADR.replace('*', "-"), lists.to_owned()] {
        for text in [text.replace('\n', "\r\n"), text.replace('\n', " \n"), text] {
            for style in STYLES {
                let findings = lint(&linter(style), std::slice::from_ref(&text)).remove(0);
                assert!(findings.iter().all(|d| d.fix.is_some()), "{findings:?}");
                let fixed = assert_structure_is_kept(&text, style, &findings);
                let left = lint(&linter(style), &[fixed]).remove(0);
                assert!(left.is_empty(), "{left:?}");
            }
        }
    }
}
