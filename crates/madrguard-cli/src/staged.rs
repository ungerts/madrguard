//! Files that get their complete content or are not touched at all: the content
//! is written to a temporary file first, which then takes the place of the
//! destination.

use std::fs::{self, File, Metadata, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, ErrorKind, Write};
use std::iter;
use std::path::{Path, PathBuf};

use madrguard_fs::display::show;
use same_file::Handle;

/// The complete new content of a file, in a temporary file next to it.
///
/// Dropping it removes the temporary file; the destination stays as it is. Only
/// a killed process leaves a temporary file behind, named
/// `.madrguard-<16 hexadecimal digits>.tmp`.
#[derive(Debug)]
pub(crate) struct Staged {
    destination: PathBuf,
    temporary: PathBuf,
    /// Whether the temporary file became the destination.
    moved: bool,
}

impl Staged {
    /// Writes `content` to a new temporary file in the directory of
    /// `destination`, and to the disk, so that a power failure after the
    /// replacement does not leave an empty file.
    ///
    /// If the destination exists, the temporary file gets its permissions and,
    /// as far as the system permits it, its owner and group (Unix). Otherwise,
    /// it gets those of any new file.
    ///
    /// A symbolic link as destination would itself be replaced; pass the result
    /// of [`link_destination`] to write through it.
    pub(crate) fn new(destination: &Path, content: &[u8]) -> io::Result<Self> {
        Self::fill(destination, |file| file.write_all(content))
    }

    /// Like [`Staged::new`], with a function that writes the content.
    pub(crate) fn fill(
        destination: &Path,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<Self> {
        let original = match fs::metadata(destination) {
            Ok(found) => Some(found),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let (temporary, mut file) = create_temporary(destination, original.is_some())?;
        // From here on, dropping `staged` removes the file.
        let staged = Self {
            destination: destination.to_path_buf(),
            temporary,
            moved: false,
        };
        if let Some(original) = &original {
            keep_properties(&file, original)?;
        }
        write(&mut file)?;
        sync(&file)?;
        Ok(staged)
    }

    /// Creates the destination. Fails with [`ErrorKind::AlreadyExists`] if
    /// anything has this name by now, also a symbolic link.
    ///
    /// The file appears with its complete content. Only where the file system
    /// has no hard links, readers can see it while it is written.
    pub(crate) fn create(self) -> io::Result<()> {
        // Unlike renaming, this never replaces a file, on any platform.
        match fs::hard_link(&self.temporary, &self.destination) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                copy_to_new_file(&self.temporary, &self.destination)
            }
            result => result,
        }
    }

    /// Puts the new content in the place of the destination in one step,
    /// whether the destination exists or not. After an error, it is unchanged.
    ///
    /// Other hard links to a replaced file keep the old content.
    pub(crate) fn replace(mut self) -> io::Result<()> {
        fs::rename(&self.temporary, &self.destination)?;
        self.moved = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.moved {
            return;
        }
        if let Err(e) = fs::remove_file(&self.temporary)
            && e.kind() != ErrorKind::NotFound
        {
            eprintln!(
                "warning: cannot remove the temporary file `{}`: {e}",
                show(&self.temporary)
            );
        }
    }
}

/// The path and every path that its last component leads to as a symbolic link.
/// The last one is no link and may not exist.
pub(crate) fn link_chain(path: &Path) -> impl Iterator<Item = PathBuf> {
    // Longer chains are rejected by the operating systems.
    const MAX_LINKS: usize = 64;
    iter::successors(Some(path.to_path_buf()), |link| {
        let next = fs::read_link(link).ok()?;
        let mut file = link.clone();
        file.pop();
        file.push(next);
        Some(file)
    })
    .take(MAX_LINKS + 1)
}

/// The file that is written when `path` is opened for writing: the end of its
/// [`link_chain`].
pub(crate) fn link_destination(path: &Path) -> PathBuf {
    link_chain(path)
        .last()
        .unwrap_or_else(|| path.to_path_buf())
}

/// Writes the file to the disk. Some file systems report errors only here.
pub(crate) fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // The file system does not offer it.
        Err(e) if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => Ok(()),
        result => result,
    }
}

/// Creates a file with an unused name in the directory of `destination`, so
/// that moving it does not cross file systems. Neither the first nor the last
/// part of the name looks like an ADR or a report.
fn create_temporary(destination: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    const ATTEMPTS: u32 = 16;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        // Until it has the permissions of the original.
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;

    let mut attempt = 0;
    loop {
        attempt += 1;
        // Randomly seeded: the process ID alone repeats in containers.
        let random = RandomState::new().hash_one(std::process::id());
        let path = destination.with_file_name(format!(".madrguard-{random:016x}.tmp"));
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempt < ATTEMPTS => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(unix)]
fn keep_properties(file: &File, original: &Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, fchown};

    let new = file.metadata()?;
    // Only a privileged user can give files away, and others can only choose
    // from their own groups. Before the permissions, because this resets some.
    if new.uid() != original.uid() {
        let _ = fchown(file, Some(original.uid()), None);
    }
    if new.gid() != original.gid() {
        let _ = fchown(file, None, Some(original.gid()));
    }
    file.set_permissions(original.permissions())
}

/// Windows: new files inherit the permissions of the directory.
#[cfg(not(unix))]
fn keep_properties(_: &File, _: &Metadata) -> io::Result<()> {
    Ok(())
}

/// Copies a file to a name that must be free. Removes an incomplete copy.
fn copy_to_new_file(source: &Path, destination: &Path) -> io::Result<()> {
    let mut source = File::open(source)?;
    write_new_file(destination, |file| io::copy(&mut source, file).map(|_| ()))
}

fn write_new_file(
    destination: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let result = write(&mut file).and_then(|()| sync(&file));
    if result.is_err() {
        // Another process may have replaced the file in the meantime.
        let is_ours = match (Handle::from_file(file), Handle::from_path(destination)) {
            (Ok(created), Ok(found)) => created == found,
            _ => false,
        };
        if is_ours && let Err(e) = fs::remove_file(destination) {
            eprintln!(
                "warning: cannot remove the incomplete file `{}`: {e}",
                show(destination)
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .expect("directory")
            .map(|entry| entry.expect("entry").file_name().into_string())
            .collect::<Result<_, _>>()
            .expect("UTF-8");
        names.sort();
        names
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).expect("read")
    }

    /// Fails like a full disk, after a part of the content.
    fn fail_halfway(file: &mut File) -> io::Result<()> {
        file.write_all(b"incompl")?;
        Err(ErrorKind::StorageFull.into())
    }

    #[test]
    fn content_appears_only_when_it_is_published() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");

        let staged = Staged::new(&file, b"first").expect("staged");
        let [temporary] = &names(dir.path())[..] else {
            panic!("expected only the temporary file");
        };
        let random = temporary
            .strip_prefix(".madrguard-")
            .and_then(|name| name.strip_suffix(".tmp"))
            .expect("documented name");
        assert!(random.len() == 16 && random.chars().all(|c| c.is_ascii_hexdigit()));
        staged.create().expect("free name");
        assert_eq!(read(&file), "first");

        let staged = Staged::new(&file, b"second").expect("staged");
        assert_eq!(read(&file), "first");
        staged.replace().expect("replaced");
        assert_eq!(read(&file), "second");
        assert_eq!(names(dir.path()), ["report.json"]);
    }

    #[test]
    fn an_error_while_writing_changes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");
        Staged::fill(&file, fail_halfway).expect_err("simulated error");
        assert!(names(dir.path()).is_empty());

        fs::write(&file, "old").expect("write");
        Staged::fill(&file, fail_halfway).expect_err("simulated error");
        assert_eq!(read(&file), "old");
        assert_eq!(names(dir.path()), ["report.json"]);
    }

    #[test]
    fn an_error_between_writing_and_replacing_changes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");
        fs::write(&file, "old").expect("write");
        // The caller gives up.
        drop(Staged::new(&file, b"new").expect("staged"));
        assert_eq!(read(&file), "old");

        // Replacing fails, because the file became a directory.
        let staged = Staged::new(&file, b"new").expect("staged");
        fs::remove_file(&file).expect("remove");
        fs::create_dir(&file).expect("directory");
        fs::write(file.join("inner"), "").expect("write");
        staged.replace().expect_err("a directory");
        assert_eq!(names(&file), ["inner"]);
        assert_eq!(names(dir.path()), ["report.json"]);
    }

    #[test]
    fn creating_never_replaces_a_file_that_appeared() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");
        let staged = Staged::new(&file, b"new").expect("staged");
        fs::write(&file, "from another process").expect("write");
        let error = staged.create().expect_err("the name is taken");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(read(&file), "from another process");
        assert_eq!(names(dir.path()), ["report.json"]);
    }

    #[test]
    fn without_hard_links_the_name_is_still_exclusive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (source, file) = (dir.path().join("source"), dir.path().join("report.json"));
        fs::write(&source, "new").expect("write");
        copy_to_new_file(&source, &file).expect("free name");
        assert_eq!(read(&file), "new");

        fs::write(&file, "from another process").expect("write");
        let error = copy_to_new_file(&source, &file).expect_err("the name is taken");
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(read(&file), "from another process");

        fs::remove_file(&file).expect("remove");
        write_new_file(&file, fail_halfway).expect_err("simulated error");
        assert_eq!(names(dir.path()), ["source"]);
    }

    /// Cleaning up removes only what this run created.
    #[cfg(unix)]
    #[test]
    fn cleaning_up_spares_the_file_of_another_process() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");
        write_new_file(&file, |_| {
            fs::remove_file(&file)?;
            fs::write(&file, "from another process")?;
            Err(ErrorKind::StorageFull.into())
        })
        .expect_err("simulated error");
        assert_eq!(read(&file), "from another process");
    }

    /// Windows refuses to replace a file that another program has opened
    /// without sharing its deletion, as most programs do.
    #[cfg(windows)]
    #[test]
    fn an_open_file_stays_as_it_is() {
        use std::os::windows::fs::OpenOptionsExt;

        const SHARE_READ_AND_WRITE: u32 = 3;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.json");
        fs::write(&file, "old").expect("write");
        let reader = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_AND_WRITE)
            .open(&file)
            .expect("open");
        let staged = Staged::new(&file, b"new").expect("staged");
        staged.replace().expect_err("open in another program");
        drop(reader);
        assert_eq!(read(&file), "old");
        assert_eq!(names(dir.path()), ["report.json"]);
    }

    #[cfg(unix)]
    #[test]
    fn permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let mode = |path: &Path| fs::metadata(path).expect("file").permissions().mode() & 0o7777;
        // Respects the umask, whatever it is.
        let usual = dir.path().join("usual");
        fs::write(&usual, "").expect("write");
        let file = dir.path().join("report.json");
        let staged = Staged::new(&file, b"new").expect("staged");
        staged.create().expect("free name");
        assert_eq!(mode(&file), mode(&usual));

        for original in [0o600, 0o640, 0o666, 0o755] {
            fs::set_permissions(&file, PermissionsExt::from_mode(original)).expect("chmod");
            let staged = Staged::new(&file, b"new").expect("staged");
            assert_eq!(mode(&staged.temporary), original);
            staged.replace().expect("replaced");
            assert_eq!(mode(&file), original);
        }
    }
}
