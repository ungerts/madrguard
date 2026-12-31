//! In-memory snapshot of the project being analyzed.
//!
//! A [`Workspace`] records what the caller knows about the project:
//!
//! * **targets**: documents selected for linting;
//! * **supporting documents**: other text files whose content is known (for
//!   example Markdown files targeted by cross-document anchors);
//! * **file system knowledge**: which paths exist, which are known to be
//!   missing, and which directories have been listed completely;
//! * **the current date**, for checks that depend on it.
//!
//! The path of a target can itself be unknown
//! ([`SourceDocument::without_path`]). Such a target is no file of the project.
//!
//! Anything not recorded is *unknown*, and checks depending on it are
//! reported as skipped rather than failed. The native CLI fills a workspace
//! from disk; a WebAssembly caller can fill one from a virtual file system.
//! Each document is parsed at most once, lazily, and the result is cached.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::OnceLock;

use crate::date::CalendarDate;
use crate::formats::{self, InputFormat, ParsedDocument, UnsupportedFormat};
use crate::source::{RelPath, SourceDocument};

/// Kind of a known file system entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
}

/// What the workspace knows about a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existence {
    /// The path exists.
    Exists(EntryKind),
    /// The path is known not to exist.
    Missing,
    /// Nothing is known about the path.
    Unknown,
}

#[derive(Debug)]
struct DocumentEntry {
    source: SourceDocument,
    format: Result<InputFormat, UnsupportedFormat>,
    parsed: OnceLock<Option<ParsedDocument>>,
}

impl DocumentEntry {
    fn new(source: SourceDocument) -> Self {
        let format = formats::detect(&source);
        Self {
            source,
            format,
            parsed: OnceLock::new(),
        }
    }

    /// The document, parsed on first access; `None` in an unsupported format.
    fn document(&self) -> Option<DocumentRef<'_>> {
        let parsed = self
            .parsed
            .get_or_init(|| {
                let format = self.format.as_ref().ok()?;
                Some(formats::parse(&self.source, *format))
            })
            .as_ref()?;
        Some(DocumentRef {
            source: &self.source,
            parsed,
        })
    }
}

/// An analyzed document: source plus parse result.
#[derive(Debug, Clone, Copy)]
pub struct DocumentRef<'a> {
    /// The source.
    pub source: &'a SourceDocument,
    /// The parse result.
    pub parsed: &'a ParsedDocument,
}

/// An in-memory project snapshot. See the [module documentation](self).
#[derive(Debug, Default)]
pub struct Workspace {
    documents: BTreeMap<RelPath, DocumentEntry>,
    /// Targets without a known path, by label. A label can equal the path of a
    /// project file, so these are kept apart.
    unlocated: BTreeMap<RelPath, DocumentEntry>,
    targets: BTreeSet<RelPath>,
    entries: BTreeMap<RelPath, EntryKind>,
    /// Paths recorded as missing. An entry with the same path takes precedence.
    missing: BTreeSet<RelPath>,
    listed: BTreeSet<RelPath>,
    today: Option<CalendarDate>,
}

impl Workspace {
    /// An empty workspace.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the current date. The core has no clock, so checks that depend
    /// on the date are skipped without it.
    pub fn set_today(&mut self, today: CalendarDate) {
        self.today = Some(today);
    }

    /// The current date, if known.
    #[must_use]
    pub fn today(&self) -> Option<CalendarDate> {
        self.today
    }

    /// Adds a document to be linted. Its path is recorded as an existing file,
    /// unless it is unknown. Replaces a target with the same path or label.
    pub fn add_target(&mut self, document: SourceDocument) {
        let path = document.path().clone();
        self.targets.insert(path.clone());
        if document.known_path().is_none() {
            self.unlocated.insert(path, DocumentEntry::new(document));
            return;
        }
        self.unlocated.remove(&path);
        self.add_file(path.clone());
        self.documents.insert(path, DocumentEntry::new(document));
    }

    /// Adds a document whose content is known but which is not linted.
    pub fn add_supporting_document(&mut self, document: SourceDocument) {
        let path = document.path().clone();
        self.add_file(path.clone());
        self.documents
            .entry(path)
            .or_insert_with(|| DocumentEntry::new(document));
    }

    /// Records that a file exists.
    pub fn add_file(&mut self, path: RelPath) {
        self.entries.insert(path, EntryKind::File);
    }

    /// Records that a directory exists.
    pub fn add_directory(&mut self, path: RelPath) {
        self.entries.insert(path, EntryKind::Directory);
    }

    /// Records that a path does not exist, unless it is recorded as existing.
    pub fn add_missing(&mut self, path: RelPath) {
        self.missing.insert(path);
    }

    /// Records that all immediate children of `dir` have been added, so that
    /// absent children are known to be missing.
    pub fn mark_listed(&mut self, dir: RelPath) {
        self.add_directory(dir.clone());
        self.listed.insert(dir);
    }

    /// Whether `dir`'s children are completely known.
    #[must_use]
    pub fn is_listed(&self, dir: &RelPath) -> bool {
        self.listed.contains(dir)
    }

    /// What is known about `path`.
    #[must_use]
    pub fn existence(&self, path: &RelPath) -> Existence {
        self.existence_with(path, &|| {})
    }

    /// Like [`Workspace::existence`]. Calls `on_lookup` for each lookup in
    /// [`closest_recorded`], so that tests can count them.
    fn existence_with(&self, path: &RelPath, on_lookup: &impl Fn()) -> Existence {
        if path.is_root() {
            return Existence::Exists(EntryKind::Directory);
        }
        let path = path.as_str();
        // What is recorded about the path or, failing that, about its closest
        // ancestor decides. A path can have any depth, so this does not recurse.
        let directory = self.with_descendant(path);
        // Ancestors of a known directory do not matter. Without this bound, a
        // recorded path next to every ancestor would make each of them count.
        let shortest = directory.map_or(0, str::len);
        let entry = closest_recorded(path, shortest, |p| {
            on_lookup();
            let mut entries = self.entries.range::<str, _>(up_to(p));
            entries.next_back().map(|(entry, _)| entry)
        });
        let missing = closest_recorded(path, shortest, |p| {
            on_lookup();
            self.missing.range::<str, _>(up_to(p)).next_back()
        });
        let known = [
            // Of equally long paths, the last one counts.
            self.absent_from_listing(path, shortest, on_lookup)
                .map(|p| (p, Existence::Missing)),
            directory.map(|p| (p, Existence::Exists(EntryKind::Directory))),
            missing.map(|p| (p, Existence::Missing)),
            entry.and_then(|p| Some((p, Existence::Exists(*self.entries.get(p)?)))),
        ];
        match known.into_iter().flatten().max_by_key(|(p, _)| p.len()) {
            Some((p, existence)) if p == path => existence,
            None | Some((_, Existence::Exists(EntryKind::Directory))) => Existence::Unknown,
            // Nothing exists below a missing path or a file.
            Some(_) => Existence::Missing,
        }
    }

    /// The longest of `path` and its ancestors that is absent from its
    /// completely listed parent directory, or would be if it were not recorded.
    /// If the parent has less than `shortest` bytes, the result can also be
    /// shorter or `None`.
    fn absent_from_listing<'p>(
        &self,
        path: &'p str,
        shortest: usize,
        on_lookup: &impl Fn(),
    ) -> Option<&'p str> {
        let parent = path.rfind('/').map_or("", |end| &path[..end]);
        let listed = closest_recorded(parent, shortest, |p| {
            on_lookup();
            self.listed.range::<str, _>(up_to(p)).next_back()
        });
        let start = match listed {
            Some(directory) => directory.len() + 1,
            None if self.listed.contains("") => 0,
            None => return None,
        };
        let end = path[start..].find('/').map_or(path.len(), |i| start + i);
        Some(&path[..end])
    }

    /// The longest of `path` and its ancestors that has a known descendant,
    /// which implies that it is a directory.
    fn with_descendant<'p>(&self, path: &'p str) -> Option<&'p str> {
        let prefix = format!("{path}/");
        let from = (Bound::Included(prefix.as_str()), Bound::Unbounded);
        // The entries that have the most in common with `prefix` are next to it.
        let after = self.entries.range::<str, _>(from).next();
        let before = self.entries.range::<str, _>(up_to(&prefix)).next_back();
        [before, after]
            .into_iter()
            .flatten()
            .filter_map(|(entry, _)| {
                let common = common_length(&prefix, entry.as_str());
                prefix.as_bytes()[..common].iter().rposition(|b| *b == b'/')
            })
            .max()
            .map(|end| &path[..end])
    }

    /// Immediate children of a listed directory, sorted; `None` if the
    /// directory was not listed.
    #[must_use]
    pub fn children(&self, dir: &RelPath) -> Option<Vec<(RelPath, EntryKind)>> {
        if !self.listed.contains(dir) {
            return None;
        }
        let prefix = if dir.is_root() {
            String::new()
        } else {
            format!("{dir}/")
        };
        // Only the entries below `dir`, which are next to each other.
        let from = (Bound::Included(prefix.as_str()), Bound::Unbounded);
        let below = self
            .entries
            .range::<str, _>(from)
            .take_while(|(path, _)| path.as_str().starts_with(&prefix))
            .filter(|(path, _)| !path.is_root());
        let mut children = BTreeMap::new();
        for (path, kind) in below {
            // Map descendants to the immediate child below `dir`.
            let rest = &path.as_str()[prefix.len()..];
            match rest.split_once('/') {
                None => {
                    children.insert(path.clone(), *kind);
                }
                Some((first, _)) => {
                    if let Ok(child) = dir.join(first) {
                        children.insert(child, EntryKind::Directory);
                    }
                }
            }
        }
        Some(children.into_iter().collect())
    }

    /// Paths of lint targets in sorted order.
    pub fn targets(&self) -> impl Iterator<Item = &RelPath> {
        self.targets.iter()
    }

    /// Whether a path is a lint target.
    #[must_use]
    pub fn is_target(&self, path: &RelPath) -> bool {
        self.targets.contains(path)
    }

    /// The entry that reports mean by `path`: a target, also one without a
    /// known path, or a supporting document.
    fn entry(&self, path: &RelPath) -> Option<&DocumentEntry> {
        self.unlocated
            .get(path)
            .or_else(|| self.documents.get(path))
    }

    /// Whether the content of the project file `path` is known.
    #[must_use]
    pub fn has_document(&self, path: &RelPath) -> bool {
        self.documents.contains_key(path)
    }

    /// The parsed content of the project file `path`, for example of a link
    /// target. Unlike [`Workspace::document`], never a target without a known
    /// path.
    #[must_use]
    pub fn project_document(&self, path: &RelPath) -> Option<DocumentRef<'_>> {
        self.documents.get(path)?.document()
    }

    /// Source of a known document, by the path that reports use.
    #[must_use]
    pub fn source(&self, path: &RelPath) -> Option<&SourceDocument> {
        self.entry(path).map(|e| &e.source)
    }

    /// Detected format of a known document, by extension. Whether the format
    /// is enabled is decided by the configuration; see
    /// [`Linter::format`](crate::Linter::format).
    #[must_use]
    pub fn format(&self, path: &RelPath) -> Option<&Result<InputFormat, UnsupportedFormat>> {
        self.entry(path).map(|e| &e.format)
    }

    /// The parsed document, by the path that reports use, parsing it on first
    /// access. `None` if unknown or in an unsupported format.
    #[must_use]
    pub fn document(&self, path: &RelPath) -> Option<DocumentRef<'_>> {
        self.entry(path)?.document()
    }

    /// All lint targets in a recognized format, parsed, regardless of which
    /// formats the configuration enables.
    pub fn target_documents(&self) -> impl Iterator<Item = DocumentRef<'_>> {
        self.targets.iter().filter_map(|p| self.document(p))
    }
}

/// The longest of `path` and its ancestors, except for the root, that is
/// recorded and has at least `shortest` bytes. `last_up_to` returns the last
/// recorded path in the sort order that is not after its argument.
///
/// Skips the ancestors that cannot be recorded according to the sort order.
/// Looking up each of them would take quadratic time for a long path similar to
/// a recorded one. Only paths recorded next to many ancestors still lead to many
/// lookups, at most one for each such path.
fn closest_recorded<'p, 'r>(
    path: &'p str,
    shortest: usize,
    last_up_to: impl Fn(&str) -> Option<&'r RelPath>,
) -> Option<&'p str> {
    let mut candidate = path;
    while !candidate.is_empty() && candidate.len() >= shortest {
        let recorded = last_up_to(candidate)?.as_str();
        if recorded == candidate {
            return Some(candidate);
        }
        // Everything sorted between an ancestor and `candidate` begins with the
        // ancestor. A recorded ancestor is therefore no longer than the part
        // that `candidate` and `recorded` have in common.
        let common = common_length(candidate, recorded);
        let end = if candidate.as_bytes().get(common) == Some(&b'/') {
            Some(common)
        } else {
            candidate.as_bytes()[..common]
                .iter()
                .rposition(|b| *b == b'/')
        };
        candidate = &candidate[..end?];
    }
    None
}

/// The number of bytes that `a` and `b` have in common at the beginning.
fn common_length(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count()
}

/// The range of everything that is not sorted after `path`.
fn up_to(path: &str) -> (Bound<&str>, Bound<&str>) {
    (Bound::Unbounded, Bound::Included(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> RelPath {
        RelPath::new(s).expect("path")
    }

    #[test]
    fn existence_from_files_and_listings() {
        let mut ws = Workspace::new();
        ws.add_file(p("docs-x.md"));
        ws.add_file(p("docs/adr/0001-a.md"));
        ws.mark_listed(p("docs/adr"));
        assert_eq!(
            ws.existence(&p("docs/adr/0001-a.md")),
            Existence::Exists(EntryKind::File)
        );
        assert_eq!(
            ws.existence(&p("docs")),
            Existence::Exists(EntryKind::Directory)
        );
        assert_eq!(ws.existence(&p("docs/adr/0002-b.md")), Existence::Missing);
        // `sub` is absent from the listed `docs/adr`, so anything below it is missing.
        assert_eq!(ws.existence(&p("docs/adr/sub/x.md")), Existence::Missing);
        assert_eq!(ws.existence(&p("elsewhere/x.md")), Existence::Unknown);
        assert_eq!(ws.existence(&p("docs/other.md")), Existence::Unknown);
        ws.add_missing(p("docs/other.md"));
        assert_eq!(ws.existence(&p("docs/other.md")), Existence::Missing);
        assert_eq!(ws.existence(&p("docs/adr/0001-a.md/x")), Existence::Missing);
    }

    /// What [`Workspace::existence`] means, one ancestor after the other.
    fn existence_by_definition(ws: &Workspace, path: &RelPath) -> Existence {
        let Some(parent) = path.parent() else {
            return Existence::Exists(EntryKind::Directory);
        };
        if let Some(kind) = ws.entries.get(path) {
            return Existence::Exists(*kind);
        }
        if ws.missing.contains(path) {
            return Existence::Missing;
        }
        if ws.entries.keys().any(|e| e != path && e.starts_with(path)) {
            return Existence::Exists(EntryKind::Directory);
        }
        if ws.listed.contains(&parent) {
            return Existence::Missing;
        }
        match existence_by_definition(ws, &parent) {
            Existence::Missing | Existence::Exists(EntryKind::File) => Existence::Missing,
            _ => Existence::Unknown,
        }
    }

    #[test]
    fn existence_equals_its_definition() {
        // `-` is sorted before `/`, and `0` after it.
        let names = ["a", "A", "a-", "a0", "é"];
        let mut paths = vec![RelPath::root()];
        let mut start = 0;
        for _ in 0..3 {
            let end = paths.len();
            for i in start..end {
                for name in names {
                    paths.push(paths[i].join(name).expect("path"));
                }
            }
            start = end;
        }
        // A simple generator (xorshift) for reproducible workspaces.
        let mut state = 0x2545_f491_u32;
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % below
        };
        for _ in 0..2_000 {
            let mut ws = Workspace::new();
            for _ in 0..random(8) {
                let path = paths[random(paths.len())].clone();
                match random(4) {
                    0 => ws.add_file(path),
                    1 => ws.add_directory(path),
                    2 => ws.add_missing(path),
                    _ => ws.mark_listed(path),
                }
            }
            for path in &paths {
                assert_eq!(
                    ws.existence(path),
                    existence_by_definition(&ws, path),
                    "{path} in {ws:?}"
                );
            }
        }
    }

    #[test]
    fn missing_and_existing_paths_in_any_order() {
        let mut ws = Workspace::new();
        ws.add_missing(p("a/x"));
        ws.add_file(p("a/x"));
        ws.add_missing(p("a/x"));
        let file = Existence::Exists(EntryKind::File);
        assert_eq!(ws.existence(&p("a/x")), file);
        ws.add_missing(p("b"));
        ws.add_file(p("b/x"));
        assert_eq!(ws.existence(&p("b")), Existence::Missing);
        assert_eq!(ws.existence(&p("b/x")), file);
        assert_eq!(ws.existence(&p("b/y")), Existence::Missing);
    }

    #[test]
    fn existence_of_very_deep_paths() {
        let prefix = "a/".repeat(200_000);
        let deep = p(&prefix);
        let mut ws = Workspace::new();
        ws.add_file(p("docs/x.md"));
        assert_eq!(ws.existence(&deep), Existence::Unknown);
        ws.add_missing(deep.clone());
        // Looking up every ancestor would compare 40 GB for each of these.
        for i in 0..20 {
            let sibling = p(&format!("{prefix}{i}"));
            assert_eq!(ws.existence(&sibling), Existence::Missing);
            let cousin = p(&format!("{prefix}../{i}/x"));
            assert_eq!(ws.existence(&cousin), Existence::Unknown);
        }
        ws.add_file(p(&format!("{prefix}x/y")));
        let directory = p(&format!("{prefix}x"));
        assert_eq!(
            ws.existence(&directory),
            Existence::Exists(EntryKind::Directory)
        );
        ws.mark_listed(RelPath::root());
        assert_eq!(
            ws.existence(&p(&prefix.replace('a', "b"))),
            Existence::Missing
        );
    }

    /// A document in a very deep directory, with something recorded next to each
    /// ancestor, can contain many short links.
    #[test]
    fn neighbors_of_ancestors_do_not_add_lookups() {
        let depth = 200;
        let records: [fn(&mut Workspace, RelPath); 4] = [
            Workspace::add_file,
            Workspace::add_directory,
            Workspace::add_missing,
            Workspace::mark_listed,
        ];
        for record in records {
            let mut ws = Workspace::new();
            let directory = "a/".repeat(depth);
            ws.add_file(p(&format!("{directory}0001-x.md")));
            for i in 1..=depth {
                record(&mut ws, p(&format!("{}-", "a/".repeat(i))));
            }
            for link in ["x", "x/y/z", "../x", "../../b/x"] {
                let path = p(&format!("{directory}{link}"));
                let lookups = std::cell::Cell::new(0);
                let existence = ws.existence_with(&path, &|| lookups.set(lookups.get() + 1));
                assert_eq!(existence, Existence::Unknown);
                let lookups = lookups.get();
                assert!(lookups < 20, "{lookups} for {link}");
            }
        }
    }

    #[test]
    fn children_of_directories_with_similar_names() {
        let mut ws = Workspace::new();
        for file in ["a-b/1.md", "a/2.md", "a/b/3.md", "a/b/c/4.md", "a0/5.md"] {
            ws.add_file(p(file));
        }
        ws.add_missing(p("a/6.md"));
        let mut children = |dir: RelPath| {
            ws.mark_listed(dir.clone());
            let children = ws.children(&dir).expect("listed");
            children
                .into_iter()
                .map(|(path, _)| path.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(children(p("a")), ["a/2.md", "a/b"]);
        assert_eq!(children(RelPath::root()), ["a", "a-b", "a0"]);
    }

    #[test]
    fn children_of_listed_directory() {
        let mut ws = Workspace::new();
        ws.add_file(p("adr/0001-a.md"));
        ws.add_file(p("adr/img/x.png"));
        ws.add_file(p("adr/notes.txt"));
        assert!(ws.children(&p("adr")).is_none());
        ws.mark_listed(p("adr"));
        let children: Vec<_> = ws
            .children(&p("adr"))
            .unwrap_or_default()
            .into_iter()
            .map(|(path, kind)| (path.as_str().to_owned(), kind))
            .collect();
        assert_eq!(
            children,
            vec![
                ("adr/0001-a.md".into(), EntryKind::File),
                ("adr/img".into(), EntryKind::Directory),
                ("adr/notes.txt".into(), EntryKind::File),
            ]
        );
    }

    #[test]
    fn targets_without_a_path_are_no_project_files() {
        let label = p("stdin.md");
        let unnamed = || SourceDocument::without_path(label.clone(), "# Input\n");
        let mut ws = Workspace::new();
        ws.add_target(unnamed());
        assert!(ws.is_target(&label));
        assert!(ws.document(&label).is_some());
        assert_eq!(ws.format(&label), Some(&Ok(InputFormat::Madr)));
        assert_eq!(ws.existence(&label), Existence::Unknown);
        assert!(!ws.has_document(&label));
        assert!(ws.project_document(&label).is_none());

        // A project file of the same name is another document.
        ws.add_supporting_document(SourceDocument::new(label.clone(), "# File\n"));
        let text = |d: Option<DocumentRef<'_>>| d.map(|d| d.source.text().to_owned());
        assert_eq!(text(ws.document(&label)).as_deref(), Some("# Input\n"));
        assert_eq!(
            text(ws.project_document(&label)).as_deref(),
            Some("# File\n")
        );
        assert_eq!(ws.target_documents().count(), 1);

        // Among targets, the last one wins, as for equal paths.
        ws.add_target(SourceDocument::new(label.clone(), "# File\n"));
        assert_eq!(text(ws.document(&label)).as_deref(), Some("# File\n"));
        ws.add_target(unnamed());
        assert_eq!(text(ws.document(&label)).as_deref(), Some("# Input\n"));
        assert_eq!(ws.target_documents().count(), 1);
    }

    #[test]
    fn parses_lazily_and_rejects_unsupported() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(p("a.md"), "# A\n"));
        ws.add_target(SourceDocument::new(p("b.txt"), "a: 1\n"));
        ws.add_target(SourceDocument::new(p("c.yaml"), "a: 1\n"));
        assert!(ws.document(&p("a.md")).is_some());
        assert!(ws.document(&p("b.txt")).is_none());
        assert!(matches!(
            ws.format(&p("b.txt")),
            Some(Err(UnsupportedFormat::Unknown(_)))
        ));
        // Whether YADR is analyzed is decided by the linter configuration.
        assert_eq!(ws.format(&p("c.yaml")), Some(&Ok(InputFormat::Yadr)));
        assert_eq!(ws.target_documents().count(), 2);
    }
}
