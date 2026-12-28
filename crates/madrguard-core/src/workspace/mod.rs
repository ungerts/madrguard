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
    entries: BTreeMap<RelPath, Option<EntryKind>>,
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
        self.entries.insert(path, Some(EntryKind::File));
    }

    /// Records that a directory exists.
    pub fn add_directory(&mut self, path: RelPath) {
        self.entries.insert(path, Some(EntryKind::Directory));
    }

    /// Records that a path does not exist.
    pub fn add_missing(&mut self, path: RelPath) {
        self.entries.entry(path).or_insert(None);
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
        if path.is_root() {
            return Existence::Exists(EntryKind::Directory);
        }
        match self.entries.get(path) {
            Some(Some(kind)) => return Existence::Exists(*kind),
            Some(None) => return Existence::Missing,
            None => {}
        }
        // A known descendant implies a directory.
        let prefix = format!("{}/", path.as_str());
        if self
            .entries
            .range::<str, _>((Bound::Included(prefix.as_str()), Bound::Unbounded))
            .take_while(|(p, _)| p.as_str().starts_with(&prefix))
            .any(|(_, kind)| kind.is_some())
        {
            return Existence::Exists(EntryKind::Directory);
        }
        // Absent from a completely listed parent means missing.
        match path.parent() {
            Some(parent) if self.listed.contains(&parent) => Existence::Missing,
            Some(parent) => match self.existence(&parent) {
                Existence::Missing => Existence::Missing,
                Existence::Exists(EntryKind::File) => Existence::Missing,
                _ => Existence::Unknown,
            },
            None => Existence::Unknown,
        }
    }

    /// Immediate children of a listed directory, sorted; `None` if the
    /// directory was not listed.
    #[must_use]
    pub fn children(&self, dir: &RelPath) -> Option<Vec<(RelPath, EntryKind)>> {
        if !self.listed.contains(dir) {
            return None;
        }
        let mut children = BTreeMap::new();
        for (path, kind) in &self.entries {
            let Some(kind) = kind else { continue };
            if !path.starts_with(dir) || path == dir {
                continue;
            }
            // Map descendants to the immediate child below `dir`.
            let rest = if dir.is_root() {
                path.as_str()
            } else {
                &path.as_str()[dir.as_str().len() + 1..]
            };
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
