//! `--fix`: writes fixed documents. A document gets its complete new content or
//! stays as it is, and only if its content is still what was analyzed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use madrguard_core::diagnostics::OperationalFailure;
use madrguard_core::{Fix, RelPath, Report, Workspace, apply_fixes};
use madrguard_fs::display::{on_one_line, show};
use madrguard_fs::load::Inputs;
use madrguard_fs::project;

use crate::staged::{Staged, link_destination};

/// Bound for fixes that undo each other.
const MAX_PASSES: usize = 10;

/// What a run with `--fix` did to each document, over all passes.
///
/// A document has the path under which it was checked, which can be a symbolic
/// link. If several checked paths lead to one file, the first one names it.
#[derive(Debug)]
pub(crate) struct Fixes {
    root: PathBuf,
    applied: usize,
    /// By the file on the disk; without the files in `failed`.
    fixed: BTreeMap<PathBuf, Fixed>,
    failed: BTreeMap<RelPath, Failed>,
    /// From the latest analysis.
    not_analyzed: Vec<OperationalFailure>,
}

#[derive(Debug)]
struct Fixed {
    path: RelPath,
    applied: usize,
}

/// A document that could not be written.
#[derive(Debug)]
struct Failed {
    file: PathBuf,
    /// The number of fixes that earlier passes applied.
    applied: usize,
    reason: Reason,
}

/// Why a document was not written.
#[derive(Debug)]
enum Reason {
    /// The content is not what was analyzed, or the path leads to another file.
    Changed,
    Missing,
    NotAFile,
    /// The number of names of the file.
    HardLinks(u64),
    Io {
        /// What failed, unless the error speaks for itself.
        step: &'static str,
        error: io::Error,
        hint: &'static str,
    },
}

impl Reason {
    fn io(step: &'static str, error: io::Error) -> Self {
        let hint = "";
        Self::Io { step, error, hint }
    }
}

/// An error while looking at the file.
impl From<io::Error> for Reason {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => Self::Missing,
            _ => Self::io("", error),
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => f.write_str(
                "the file has changed since it was analyzed; it was not overwritten, \
                 run madrguard again",
            ),
            Self::Missing => f.write_str("the file no longer exists"),
            Self::NotAFile => f.write_str("it is no longer a regular file"),
            Self::HardLinks(names) => write!(
                f,
                "the file has {names} hard links, and replacing it would separate this one from \
                 the others; the existing file is unchanged; edit it by hand, or replace the \
                 hard links with copies or symbolic links"
            ),
            Self::Io { step, error, hint } => {
                write!(f, "{step}{error}{hint}; the existing file is unchanged")
            }
        }
    }
}

impl Fixes {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            applied: 0,
            fixed: BTreeMap::new(),
            failed: BTreeMap::new(),
            not_analyzed: Vec::new(),
        }
    }

    /// The number of applied fixes.
    pub(crate) fn applied(&self) -> usize {
        self.applied
    }

    /// The number of documents that could not be written.
    pub(crate) fn failed(&self) -> usize {
        self.failed.len()
    }

    /// Fixes and analyzes again until nothing changes, because fixes that
    /// overlap are not applied together. `inputs` are up to date afterwards.
    ///
    /// # Errors
    ///
    /// Returns the error of `rediscover`. Documents that cannot be written are
    /// no error; the others are fixed nevertheless.
    pub(crate) fn apply_all<E>(
        &mut self,
        inputs: &mut Inputs,
        mut analyze: impl FnMut(&Inputs) -> (Workspace, Report),
        mut rediscover: impl FnMut() -> Result<Inputs, E>,
    ) -> Result<(), E> {
        for _ in 0..MAX_PASSES {
            let (workspace, report) = analyze(inputs);
            let before = self.applied;
            self.apply(&workspace, &report);
            if self.applied == before {
                break;
            }
            *inputs = rediscover()?;
        }
        Ok(())
    }

    /// Writes the documents for which the report contains fixes. A document
    /// that could not be written in an earlier pass is not tried again: the
    /// reason rarely disappears, and a file that somebody else changes is
    /// better left alone.
    fn apply(&mut self, workspace: &Workspace, report: &Report) {
        self.record_not_analyzed(report);
        let mut by_file: BTreeMap<&RelPath, Vec<&Fix>> = BTreeMap::new();
        for d in &report.diagnostics {
            if let Some(fix) = &d.fix
                && workspace.is_target(&d.location.path)
            {
                by_file.entry(&d.location.path).or_default().push(fix);
            }
        }
        let mut attempted: BTreeSet<PathBuf> =
            self.failed.values().map(|f| f.file.clone()).collect();
        for (path, fixes) in by_file {
            let Some(source) = workspace.source(path) else {
                continue;
            };
            let result = apply_fixes(source.text(), fixes);
            if result.applied == 0 || result.text == source.text() {
                continue;
            }
            let native = project::to_abs(&self.root, path);
            let file = destination(&native);
            // Several checked paths can lead to one file. After its first fix,
            // the others are outdated; the next pass analyzes them again.
            if self.failed.contains_key(path) || !attempted.insert(file.clone()) {
                continue;
            }
            match replace(&native, source.text().as_bytes(), result.text.as_bytes()) {
                Ok(()) => self.succeeded(path, file, result.applied),
                Err(reason) => self.failed_with(path, file, reason),
            }
        }
    }

    fn succeeded(&mut self, path: &RelPath, file: PathBuf, applied: usize) {
        self.applied += applied;
        let fixed = self.fixed.entry(file).or_insert_with(|| Fixed {
            path: path.clone(),
            applied: 0,
        });
        fixed.applied += applied;
    }

    fn failed_with(&mut self, path: &RelPath, file: PathBuf, reason: Reason) {
        // A file that is gone cannot be resolved, so its path has to suffice.
        let known = if self.fixed.contains_key(&file) {
            Some(file.clone())
        } else {
            let same_path = self.fixed.iter().find(|(_, fixed)| fixed.path == *path);
            same_path.map(|(file, _)| file.clone())
        };
        let earlier = known.and_then(|file| self.fixed.remove(&file));
        let failed = Failed {
            file,
            applied: earlier.map_or(0, |fixed| fixed.applied),
            reason,
        };
        self.failed.insert(path.clone(), failed);
    }

    /// Remembers which inputs the latest analysis could not analyze: nobody
    /// knows whether they need fixes.
    pub(crate) fn record_not_analyzed(&mut self, report: &Report) {
        self.not_analyzed.clone_from(&report.failures);
    }

    /// Adds to an error message how many fixes were applied before, and the
    /// state of every document that is not simply unchanged. The list is
    /// complete, however long: the user has to know what was changed. What
    /// needs attention comes last, where a terminal shows it.
    pub(crate) fn append_to(&self, message: &str) -> String {
        let mut text = match self.applied {
            0 => format!("{message}; no fixes were applied"),
            1 => format!("{message}; 1 fix was already applied"),
            n => format!("{message}; {n} fixes were already applied"),
        };
        let mut lines = Vec::new();
        let mut fixed: Vec<_> = self.fixed.values().collect();
        fixed.sort_by_key(|fixed| &fixed.path);
        for Fixed { path, applied } in fixed {
            lines.push(format!("fixed: {} ({})", self.show(path), count(*applied)));
        }
        for (path, failed) in &self.failed {
            let (path, reason) = (self.show(path), &failed.reason);
            lines.push(match failed.applied {
                0 => format!("not fixed: {path}: {reason}"),
                n => format!(
                    "partly fixed: {path} ({} before this error): {reason}",
                    count(n)
                ),
            });
        }
        for failure in &self.not_analyzed {
            let path = failure.path.as_ref().map(|path| self.show(path) + ": ");
            let path = path.unwrap_or_default();
            let message = on_one_line(&failure.message);
            lines.push(format!("not analyzed: {path}{message}"));
        }
        if !lines.is_empty() {
            text.push(':');
        }
        for line in lines {
            text.push_str("\n  ");
            text.push_str(&line);
        }
        text
    }

    /// A path as in the other error messages.
    fn show(&self, path: &RelPath) -> String {
        format!("`{}`", show(&project::to_abs(&self.root, path)))
    }
}

fn count(fixes: usize) -> String {
    format!("{fixes} fix{}", if fixes == 1 { "" } else { "es" })
}

/// The file behind all symbolic links, spelled as on the disk: a file that is
/// replaced gets the spelling of the new name, also where letter case or short
/// names (Windows) make no difference for finding it.
fn destination(path: &Path) -> PathBuf {
    // Some file systems on Windows do not support the resolution.
    path.canonicalize()
        .unwrap_or_else(|_| link_destination(path))
}

/// Replaces the content of a document, if it still is `analyzed`.
fn replace(path: &Path, analyzed: &[u8], fixed: &[u8]) -> Result<(), Reason> {
    replace_with(path, analyzed, |file| file.write_all(fixed), |_| ())
}

/// The moments at which tests interfere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The new content is complete, but the document was not compared again.
    Written,
    /// Nothing is left to do but the replacement.
    Compared,
}

fn replace_with(
    path: &Path,
    analyzed: &[u8],
    write: impl FnOnce(&mut File) -> io::Result<()>,
    after: impl Fn(Step),
) -> Result<(), Reason> {
    let file = examine(path, analyzed)?;
    let staged = Staged::fill(&file, write)
        .map_err(|e| Reason::io("a temporary file cannot be written in its directory: ", e))?;
    after(Step::Written);
    // Writing takes time. What changes after this comparison is lost.
    if examine(path, analyzed)? != file {
        return Err(Reason::Changed);
    }
    after(Step::Compared);
    staged.replace().map_err(|error| Reason::Io {
        step: "it cannot be replaced: ",
        hint: if cfg!(windows) && error.kind() == ErrorKind::PermissionDenied {
            "; it may be open in another program"
        } else {
            ""
        },
        error,
    })
}

/// Returns the file to replace, if this is safe at the moment.
fn examine(path: &Path, analyzed: &[u8]) -> Result<PathBuf, Reason> {
    let destination = destination(path);
    // Before opening, because opening a pipe can block.
    if !fs::metadata(&destination)?.is_file() {
        return Err(Reason::NotAFile);
    }
    // Replacing needs only access to the directory. A file that is protected
    // against writing has to stay as it is nevertheless.
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&destination)?;
    let names = hard_links(&file, &file.metadata()?);
    if names > 1 {
        return Err(Reason::HardLinks(names));
    }
    let mut content = Vec::with_capacity(analyzed.len());
    file.read_to_end(&mut content)?;
    if content != analyzed {
        return Err(Reason::Changed);
    }
    Ok(destination)
}

/// The number of names of a file. Not every file system knows it.
#[cfg(unix)]
fn hard_links(_: &File, metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(metadata)
}

#[cfg(windows)]
fn hard_links(file: &File, _: &Metadata) -> u64 {
    // The same function of the standard library is unstable.
    winapi_util::file::information(file).map_or(1, |found| found.number_of_links())
}

#[cfg(not(any(unix, windows)))]
fn hard_links(_: &File, _: &Metadata) -> u64 {
    1
}

#[cfg(test)]
mod tests {
    use madrguard_core::{Config, Linter};
    use madrguard_fs::{FsError, load};
    use tempfile::TempDir;

    use super::*;

    const OLD: &str = "# Old \r\n";
    const NEW: &str = "# Old\r\n";
    const FOREIGN: &str = "# Old, but edited \r\n";

    fn document() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("0001-x.md");
        fs::write(&file, OLD).expect("write");
        (dir, file)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).expect("read")
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).expect("directory").count()
    }

    fn fix(path: &Path) -> Result<(), Reason> {
        replace(path, OLD.as_bytes(), NEW.as_bytes())
    }

    /// Fixes while `interfere` runs at the given step; returns the message.
    fn fix_disturbed(path: &Path, at: Step, interfere: impl Fn()) -> String {
        let write = |file: &mut File| file.write_all(NEW.as_bytes());
        let after = |step| {
            if step == at {
                interfere();
            }
        };
        replace_with(path, OLD.as_bytes(), write, after)
            .expect_err("disturbed")
            .to_string()
    }

    /// Creates a symbolic link, if this user may do so (Windows).
    fn symlink(destination: impl AsRef<Path>, link: &Path) -> bool {
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(destination, link);
        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_file(destination, link);
        match result {
            Err(e) if cfg!(windows) => {
                eprintln!("not tested: cannot create symbolic links: {e}");
                false
            }
            result => {
                result.expect("symbolic link");
                true
            }
        }
    }

    #[test]
    fn an_error_while_writing_leaves_the_original() {
        let (dir, file) = document();
        let write = |file: &mut File| {
            file.write_all(b"# O")?;
            Err(ErrorKind::StorageFull.into())
        };
        let message = replace_with(&file, OLD.as_bytes(), write, |_| ())
            .expect_err("simulated error")
            .to_string();
        assert!(message.contains("temporary file cannot be written"));
        assert!(message.ends_with("; the existing file is unchanged"));
        assert_eq!(read(&file), OLD);
        assert_eq!(entries(dir.path()), 1);
    }

    #[test]
    fn an_error_while_replacing_leaves_the_original() {
        let (dir, file) = document();
        let moved = dir.path().join("moved.md");
        let message = fix_disturbed(&file, Step::Compared, || {
            // A directory with content cannot be replaced by a file.
            fs::rename(&file, &moved).expect("rename");
            fs::create_dir(&file).expect("directory");
            fs::write(file.join("inner"), "").expect("write");
        });
        assert!(message.contains("it cannot be replaced: "), "{message}");
        assert_eq!(read(&moved), OLD);
        assert_eq!((entries(&file), entries(dir.path())), (1, 2));
    }

    #[test]
    fn foreign_changes_are_kept() {
        let (dir, file) = document();
        fs::write(&file, FOREIGN).expect("write");
        let message = fix(&file).expect_err("changed").to_string();
        assert!(message.contains("changed since it was analyzed"));
        assert_eq!(read(&file), FOREIGN);

        // While the new content was written.
        fs::write(&file, OLD).expect("write");
        let message = fix_disturbed(&file, Step::Written, || {
            fs::write(&file, FOREIGN).expect("write");
        });
        assert!(message.contains("changed since it was analyzed"));
        assert_eq!(read(&file), FOREIGN);
        assert_eq!(entries(dir.path()), 1);
    }

    #[test]
    fn a_file_that_disappears_is_not_created_again() {
        let (dir, file) = document();
        let message = fix_disturbed(&file, Step::Written, || {
            fs::remove_file(&file).expect("remove");
        });
        assert!(message.ends_with("the file no longer exists"), "{message}");
        assert_eq!(entries(dir.path()), 0);
        let message = fix(&file).expect_err("missing").to_string();
        assert!(message.ends_with("the file no longer exists"), "{message}");
        assert_eq!(entries(dir.path()), 0);

        fs::create_dir(&file).expect("directory");
        let message = fix(&file).expect_err("a directory").to_string();
        assert!(message.ends_with("no longer a regular file"), "{message}");
        assert_eq!((entries(&file), entries(dir.path())), (0, 1));
    }

    #[test]
    fn hard_links_are_refused() {
        let (dir, file) = document();
        let other = dir.path().join("other.md");
        fs::hard_link(&file, &other).expect("hard link");
        let message = fix(&file).expect_err("hard links").to_string();
        assert!(message.contains("the file has 2 hard links"), "{message}");
        assert_eq!((read(&file), read(&other)), (OLD.into(), OLD.into()));
        fs::remove_file(&other).expect("remove");

        let message = fix_disturbed(&file, Step::Written, || {
            fs::hard_link(&file, &other).expect("hard link");
        });
        assert!(message.contains("the file has 2 hard links"), "{message}");
        fs::remove_file(&other).expect("remove");
        fix(&file).expect("the only name");
        assert_eq!(read(&file), NEW);
        assert_eq!(entries(dir.path()), 1);
    }

    #[test]
    fn symbolic_links_are_written_through() {
        let (dir, _) = document();
        fs::create_dir(dir.path().join("elsewhere")).expect("directory");
        let target = dir.path().join("elsewhere/target.md");
        fs::write(&target, OLD).expect("write");
        let inner = dir.path().join("inner.md");
        let outer = dir.path().join("outer.md");
        if !symlink(Path::new("elsewhere").join("target.md"), &inner) {
            return;
        }
        assert!(symlink(&inner, &outer));
        fix(&outer).expect("fixed");
        assert_eq!(read(&target), NEW);
        assert!(outer.is_symlink() && inner.is_symlink());
        assert_eq!(entries(&dir.path().join("elsewhere")), 1);

        // The link leads to another file with the same content by now.
        fs::write(&target, OLD).expect("write");
        let other = dir.path().join("other.md");
        fs::write(&other, OLD).expect("write");
        let message = fix_disturbed(&outer, Step::Written, || {
            fs::remove_file(&inner).expect("remove");
            assert!(symlink("other.md", &inner));
        });
        assert!(message.contains("changed since it was analyzed"));
        assert_eq!((read(&target), read(&other)), (OLD.into(), OLD.into()));
    }

    /// The name on the disk stays, although another spelling finds the file.
    #[test]
    fn the_spelling_of_the_name_stays() {
        let (dir, file) = document();
        let shouted = dir.path().join("0001-X.MD");
        if !shouted.exists() {
            eprintln!("not tested: the file system distinguishes letter case");
            return;
        }
        fix(&shouted).expect("fixed");
        assert_eq!(read(&file), NEW);
        let entry = fs::read_dir(dir.path()).expect("directory").next();
        let name = entry.expect("file").expect("entry").file_name();
        assert_eq!(name, "0001-x.md");
    }

    /// Analyzes the directory like a run with `--fix`.
    fn analyze(inputs: &Inputs) -> (Workspace, Report) {
        let linter = Linter::new(Config::default()).expect("configuration");
        let (workspace, failures) = load::build_workspace(inputs);
        let resources = madrguard_core::ResourceResults::disabled();
        let mut report = linter.analyze(&workspace, &resources).report;
        report.failures.extend(failures);
        (workspace, report)
    }

    fn discover(root: &Path) -> Result<Inputs, FsError> {
        load::discover(root, &[root.to_path_buf()], &Config::default())
    }

    /// Runs all passes; `interfere` runs after each pass that changed a file.
    fn run(root: &Path, mut interfere: impl FnMut()) -> (Fixes, Result<(), FsError>) {
        let mut fixes = Fixes::new(root);
        let mut inputs = discover(root).expect("inputs");
        let rediscover = || {
            interfere();
            discover(root)
        };
        let result = fixes.apply_all(&mut inputs, analyze, rediscover);
        (fixes, result)
    }

    /// The passes of a run, with changes by others between analysis and writing.
    #[test]
    fn every_pass_compares_with_its_own_analysis() {
        let (dir, file) = document();
        let analyze = || analyze(&discover(dir.path()).expect("inputs"));
        let mut fixes = Fixes::new(dir.path());

        let (workspace, report) = analyze();
        fixes.apply(&workspace, &report);
        assert_eq!((read(&file), fixes.applied()), (NEW.to_owned(), 1));
        assert_eq!(fixes.failed(), 0);

        fs::write(&file, FOREIGN).expect("write");
        let (workspace, report) = analyze();
        let edited = "# Edited again \n";
        fs::write(&file, edited).expect("write");
        fixes.apply(&workspace, &report);
        assert_eq!((read(&file), fixes.applied()), (edited.to_owned(), 1));
        assert_eq!(fixes.failed(), 1);

        assert_eq!(entries(dir.path()), 1);
    }

    #[test]
    fn a_file_that_fails_in_a_later_pass_is_partly_fixed() {
        let (dir, file) = document();
        let other = dir.path().join("0002-y.md");
        fs::write(&other, OLD).expect("write");
        let elsewhere = tempfile::tempdir().expect("tempdir");
        let link = elsewhere.path().join("link.md");
        let (fixes, result) = run(dir.path(), || {
            if !link.exists() {
                fs::write(&file, OLD).expect("write");
                fs::hard_link(&file, &link).expect("hard link");
            }
        });
        result.expect("discovery");
        let expected = format!(
            "x; 2 fixes were already applied:\n  \
             fixed: `{}` (1 fix)\n  \
             partly fixed: `{}` (1 fix before this error): {}",
            other.display(),
            file.display(),
            Reason::HardLinks(2)
        );
        assert_eq!(fixes.append_to("x"), expected);
        assert_eq!((read(&file), read(&other)), (OLD.into(), NEW.into()));
    }

    /// The reason is gone in the second pass, but the file stays as it is.
    #[test]
    fn a_failed_file_is_not_tried_again() {
        let (dir, file) = document();
        let other = dir.path().join("0002-y.md");
        fs::write(&other, OLD).expect("write");
        let elsewhere = tempfile::tempdir().expect("tempdir");
        let link = elsewhere.path().join("link.md");
        fs::hard_link(&file, &link).expect("hard link");
        let mut passes = 0;
        let (fixes, result) = run(dir.path(), || {
            passes += 1;
            fs::remove_file(&link).expect("remove");
        });
        result.expect("discovery");
        assert_eq!((passes, fixes.applied(), fixes.failed()), (1, 1, 1));
        assert_eq!((read(&file), read(&other)), (OLD.into(), NEW.into()));
    }

    #[test]
    fn a_document_that_disappears_after_its_fix_is_one_file() {
        let (dir, file) = document();
        let mut fixes = Fixes::new(dir.path());
        let inputs = discover(dir.path()).expect("inputs");
        let (workspace, report) = analyze(&inputs);
        fixes.apply(&workspace, &report);
        fs::remove_file(&file).expect("remove");
        fixes.apply(&workspace, &report);
        let message = fixes.append_to("x");
        assert!(message.contains("partly fixed: "), "{message}");
        assert!(message.ends_with("the file no longer exists"), "{message}");
        assert_eq!(message.lines().count(), 2, "{message}");
    }

    /// The directory disappears while files are discovered again.
    #[test]
    fn an_error_between_passes_keeps_the_results() {
        let outer = tempfile::tempdir().expect("tempdir");
        let root = outer.path().join("adr");
        fs::create_dir(&root).expect("directory");
        for name in ["0002-y.md", "0001-x.md"] {
            fs::write(root.join(name), OLD).expect("write");
        }
        fs::write(root.join("0003-z.md"), [0xff]).expect("write");
        let (fixes, result) = run(&root, || {
            fs::rename(&root, outer.path().join("moved")).expect("rename");
        });
        result.expect_err("the directory is gone");
        let show = |name| root.join(name).display().to_string();
        assert_eq!(
            fixes.append_to("x"),
            format!(
                "x; 2 fixes were already applied:\n  fixed: `{}` (1 fix)\n  \
                 fixed: `{}` (1 fix)\n  not analyzed: `{}`: file is not valid UTF-8",
                show("0001-x.md"),
                show("0002-y.md"),
                show("0003-z.md")
            )
        );
    }

    /// Windows refuses to replace a file that another program has opened
    /// without sharing its deletion, as most programs do.
    #[cfg(windows)]
    #[test]
    fn a_file_open_in_another_program_stays_as_it_is() {
        use std::os::windows::fs::OpenOptionsExt;

        const SHARE_READ_AND_WRITE: u32 = 3;
        let (dir, file) = document();
        let editor = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_AND_WRITE)
            .open(&file)
            .expect("open");
        let message = fix(&file).expect_err("open").to_string();
        drop(editor);
        assert!(message.contains("may be open in another program"));
        assert_eq!(read(&file), OLD);
        assert_eq!(entries(dir.path()), 1);
    }

    #[cfg(unix)]
    #[test]
    fn permissions_stay() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let (_dir, file) = document();
        for mode in [0o600, 0o640, 0o664, 0o755] {
            fs::write(&file, OLD).expect("write");
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).expect("chmod");
            let before = fs::metadata(&file).expect("file");
            fix(&file).expect("fixed");
            let after = fs::metadata(&file).expect("file");
            assert_eq!(after.mode(), before.mode());
            assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
            assert_eq!(read(&file), NEW);
        }
    }
}
