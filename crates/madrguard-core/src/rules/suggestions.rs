//! Suggestions for misspelled names, such as "did you mean `0002-y.md`?".
//!
//! Finding one means comparing a name with all candidates. For many wrong names
//! and many candidates, this takes quadratic time, also for input from others.
//! The effort of one run is therefore bounded; findings beyond the bound are
//! reported without a suggestion.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::formats::madr::MarkdownSyntax;
use crate::source::{RelPath, SourceDocument};
use crate::workspace::Workspace;

/// Characters and table cells that a run may read, a few seconds of work at most.
/// For how many links this is enough depends on the number of candidates, on
/// their length and on how similar they are.
const EFFORT: u64 = 1_000_000_000;

/// The suggestions for the names that were looked up. Many links can contain the
/// same wrong name.
type Results = BTreeMap<String, Option<String>>;

/// What the rules share within one run to make suggestions.
#[derive(Debug)]
pub(crate) struct Suggestions {
    remaining: Cell<u64>,
    /// The listed directories that were needed.
    directories: RefCell<BTreeMap<RelPath, Directory>>,
    /// The results for anchors in each document. Its path can be a mere label,
    /// which can equal the path of another document; `true` if it is known.
    anchors: RefCell<BTreeMap<(RelPath, bool), Results>>,
}

#[derive(Debug)]
struct Directory {
    /// The names of the files and directories in it.
    names: Vec<String>,
    results: Results,
}

impl Default for Suggestions {
    fn default() -> Self {
        Self::with_effort(EFFORT)
    }
}

impl Suggestions {
    pub(crate) fn with_effort(effort: u64) -> Self {
        Self {
            remaining: Cell::new(effort),
            directories: RefCell::default(),
            anchors: RefCell::default(),
        }
    }

    /// The name of a sibling of `path` that differs only in letter case, or by a
    /// small typo, if the parent directory is listed.
    pub(crate) fn sibling(&self, workspace: &Workspace, path: &RelPath) -> Option<String> {
        let name = path.file_name()?;
        let mut directories = self.directories.borrow_mut();
        let directory = match directories.entry(path.parent()?) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let children = workspace.children(entry.key())?;
                let names = children.iter().filter_map(|(path, _)| path.file_name());
                entry.insert(Directory {
                    names: names.map(str::to_owned).collect(),
                    results: Results::new(),
                })
            }
        };
        let names = directory.names.iter().map(String::as_str);
        reuse(&mut directory.results, name, || {
            self.closest(name, names, str::eq_ignore_ascii_case, |_| 2)
        })
    }

    /// The anchor in `document` that is similar to `wanted`, a slug.
    pub(crate) fn anchor(
        &self,
        document: &SourceDocument,
        syntax: &MarkdownSyntax,
        wanted: &str,
    ) -> Option<String> {
        let key = (document.path().clone(), document.known_path().is_some());
        let mut anchors = self.anchors.borrow_mut();
        reuse(anchors.entry(key).or_default(), wanted, || {
            let limit = |anchor: &str| 2.max(anchor.len() / 5);
            self.closest(wanted, syntax.anchors(), |a, b| a == b, limit)
        })
    }

    /// The candidate with the fewest differences from `wanted`, the first in
    /// alphabetical order if there are several. `same` returns whether a
    /// candidate counts as equal, `limit` how many differences are acceptable
    /// for it. `None` also if the effort of the run is used up: a part of the
    /// candidates is no basis for a suggestion.
    fn closest<'c>(
        &self,
        wanted: &str,
        candidates: impl IntoIterator<Item = &'c str>,
        same: impl Fn(&str, &str) -> bool,
        limit: impl Fn(&str) -> usize,
    ) -> Option<&'c str> {
        self.spend(wanted.len())?;
        let mut table = Table::new(wanted);
        let mut best: Option<(usize, &str)> = None;
        for candidate in candidates {
            self.spend(1 + candidate.len())?;
            let distance = if same(candidate, wanted) {
                Some(0)
            } else {
                table.distance(candidate, limit(candidate), |cells| self.spend(cells))?
            };
            if let Some(distance) = distance
                && best.is_none_or(|best| (distance, candidate) < best)
            {
                best = Some((distance, candidate));
            }
        }
        best.map(|(_, candidate)| candidate)
    }

    /// `None` once the effort of the run is used up.
    fn spend(&self, effort: usize) -> Option<()> {
        let left = self.remaining.get().checked_sub(effort as u64);
        self.remaining.set(left.unwrap_or(0));
        left.map(|_| ())
    }
}

/// The result for `wanted`, computed only the first time.
fn reuse<'c>(
    results: &mut Results,
    wanted: &str,
    compute: impl FnOnce() -> Option<&'c str>,
) -> Option<String> {
    if let Some(result) = results.get(wanted) {
        return result.clone();
    }
    let result = compute().map(str::to_owned);
    results.insert(wanted.to_owned(), result.clone());
    result
}

/// Two rows of the table for the Levenshtein distance from one text.
struct Table {
    text: Vec<char>,
    previous: Vec<usize>,
    current: Vec<usize>,
}

impl Table {
    fn new(text: &str) -> Self {
        let text: Vec<char> = text.chars().collect();
        let row = vec![0; text.len() + 1];
        Self {
            previous: row.clone(),
            current: row,
            text,
        }
    }

    /// The distance from `other`; the inner `None` if it exceeds `limit`, the
    /// outer one if `spend` returns it. `spend` learns the number of cells of
    /// each row. Only cells at most `limit` away from the diagonal can matter;
    /// the others are neither written nor read.
    fn distance(
        &mut self,
        other: &str,
        limit: usize,
        spend: impl Fn(usize) -> Option<()>,
    ) -> Option<Option<usize>> {
        let length = self.text.len();
        if other.chars().count().abs_diff(length) > limit {
            return Some(None);
        }
        let beyond = limit + 1;
        for (cell, distance) in self.previous.iter_mut().zip(0..=limit) {
            *cell = distance;
        }
        for (i, character) in (1_usize..).zip(other.chars()) {
            let first = i.saturating_sub(limit).max(1);
            let last = (i + limit).min(length);
            spend(1 + (last + 1).saturating_sub(first))?;
            let (previous, current) = (&self.previous, &mut self.current);
            current[first - 1] = if first == 1 { i.min(beyond) } else { beyond };
            let mut smallest = current[first - 1];
            for j in first..=last {
                let replaced = previous[j - 1] + usize::from(character != self.text[j - 1]);
                let above = if j == i + limit { beyond } else { previous[j] };
                current[j] = replaced.min(above + 1).min(current[j - 1] + 1).min(beyond);
                smallest = smallest.min(current[j]);
            }
            if smallest > limit {
                return Some(None);
            }
            std::mem::swap(&mut self.previous, &mut self.current);
        }
        Some(Some(self.previous[length]).filter(|distance| *distance <= limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::edit_distance_for_suggestions as edit_distance;

    /// All words of up to four letters from `a`, `b` and `ü`.
    fn words() -> Vec<String> {
        let mut words = vec![String::new()];
        let mut start = 0;
        for _ in 0..4 {
            let end = words.len();
            for i in start..end {
                for letter in ['a', 'b', 'ü'] {
                    words.push(format!("{}{letter}", words[i]));
                }
            }
            start = end;
        }
        words
    }

    #[test]
    fn distance_equals_the_unbounded_one_up_to_the_limit() {
        let words = words();
        for a in &words {
            let mut table = Table::new(a);
            for b in &words {
                let expected = edit_distance(a, b);
                for limit in 0..=5 {
                    assert_eq!(
                        table.distance(b, limit, |_| Some(())),
                        Some(Some(expected).filter(|d| *d <= limit)),
                        "{a:?} {b:?} {limit}"
                    );
                }
            }
        }
    }

    #[test]
    fn closest_equals_comparing_all_candidates() {
        let suggestions = Suggestions::default();
        let names = words();
        for wanted in ["abc", "ABC", "Üab", "bbaab", "ü", "xyz", ""] {
            let mut expected: Vec<_> = names
                .iter()
                .map(|n| match n.eq_ignore_ascii_case(wanted) {
                    true => (0, n.as_str()),
                    false => (edit_distance(n, wanted), n.as_str()),
                })
                .filter(|(distance, _)| *distance <= 2)
                .collect();
            expected.sort_unstable();
            // In any order of the candidates.
            let names = || names.iter().map(String::as_str);
            let same = str::eq_ignore_ascii_case;
            let expected = expected.first().map(|(_, name)| *name);
            assert_eq!(suggestions.closest(wanted, names(), same, |_| 2), expected);
            let reversed = names().collect::<Vec<_>>().into_iter().rev();
            assert_eq!(suggestions.closest(wanted, reversed, same, |_| 2), expected);
        }
    }

    #[test]
    fn the_same_missing_file_costs_effort_once() {
        let path = |s: &str| RelPath::new(s).expect("path");
        let mut workspace = Workspace::new();
        workspace.add_file(path("adr/0002-y.md"));
        workspace.mark_listed(path("adr"));
        let suggestions = Suggestions::with_effort(1_000);
        for _ in 0..1_000 {
            let sibling = suggestions.sibling(&workspace, &path("adr/0002-z.md"));
            assert_eq!(sibling.as_deref(), Some("0002-y.md"));
        }
    }

    #[test]
    fn the_same_anchor_costs_effort_once_for_each_document() {
        let label = RelPath::new("a.md").expect("path");
        let mut project = Workspace::new();
        project.add_target(SourceDocument::new(label.clone(), "# Abcx\n"));
        let mut unnamed = Workspace::new();
        unnamed.add_target(SourceDocument::without_path(label.clone(), "# Abcy\n"));
        let suggestions = Suggestions::with_effort(1_000);
        for _ in 0..1_000 {
            for (workspace, expected) in [(&project, "abcx"), (&unnamed, "abcy")] {
                let document = workspace.document(&label).expect("document");
                let syntax = document.parsed.markdown().expect("Markdown");
                let anchor = suggestions.anchor(document.source, syntax, "abcd");
                assert_eq!(anchor.as_deref(), Some(expected));
            }
        }
    }

    #[test]
    fn no_suggestion_beyond_the_effort() {
        let suggestions = Suggestions::with_effort(1_000);
        let closest = |names: &[&'static str]| {
            suggestions.closest("abcd", names.iter().copied(), |a, b| a == b, |_| 2)
        };
        assert_eq!(closest(&["abcx"]), Some("abcx"));
        assert_eq!(closest(&["abcx"; 100]), None);
        assert_eq!(closest(&["abcx"]), None, "the effort stays used up");
    }
}
