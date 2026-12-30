//! Writing results: to stdout, or to the `--output` file, whose path is checked first.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Seek, Write};
use std::path::{Path, PathBuf};

use madrguard_core::Linter;
use madrguard_fs::load::{self, Inputs};
use madrguard_fs::project::{self, Project};
use same_file::Handle;

use crate::CliError;
use crate::staged::{Staged, link_chain, link_destination, sync};

/// Writes to stdout. A closed pipe (for example `| head`) is not an error.
pub(crate) fn write_stdout(text: &str) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(CliError::Io(format!("cannot write to stdout: {e}"))),
    }
}

/// Rejects an output target that is one of the files this run reads: the
/// active configuration, a checked document, or a document read to check
/// links to its headings. Files are compared by identity, so other spellings
/// of the path, symbolic links and hard links are recognized as well.
pub(crate) fn reject_input_as_target(
    target: &Path,
    project: &Project,
    inputs: &Inputs,
    linter: &Linter,
) -> Result<(), CliError> {
    // A target that does not exist cannot be an input. Devices and pipes
    // cannot be one either, and opening a pipe could block.
    if !target.is_file() {
        return Ok(());
    }
    let target_file = ExistingFile::new(target);
    let reject = |role: &str| {
        Err(CliError::Usage(format!(
            "output file `{}` is {role}; choose another file, --force does not lift this protection",
            target.display()
        )))
    };

    if let Some(config) = &project.config_path
        && target_file.is(config)
    {
        return reject("the active configuration file");
    }
    if inputs.files.values().any(|file| target_file.is(file)) {
        return reject("one of the checked documents");
    }
    let (workspace, _) = load::build_workspace(inputs);
    let supporting = linter.requirements(&workspace).documents;
    if supporting
        .iter()
        .any(|path| target_file.is(&project::to_abs(&project.root, path)))
    {
        return reject("read to check links in the checked documents");
    }
    Ok(())
}

/// Rejects an output target that predictably cannot be written: it exists and
/// `force` is not set, it is a directory or a socket, or its parent directory
/// is missing.
///
/// Nothing is opened, created or changed, so this can run before the first
/// side effect. Success is no guarantee: missing permissions or a full disk,
/// for example, only show when the report is written.
pub(crate) fn check_target(target: &Path, force: bool) -> Result<(), CliError> {
    let reject = |reason: String| {
        Err(CliError::Usage(format!(
            "output file `{}` {reason}",
            target.display()
        )))
    };
    match fs::metadata(target) {
        Ok(found) if found.is_dir() => reject("is a directory".into()),
        Ok(found) if is_socket(&found) => reject("is a socket".into()),
        Ok(_) if !force => Err(already_exists(target)),
        // Including devices and pipes such as `/dev/stdout`.
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            let file = link_destination(target);
            let Some(parent) = file.parent() else {
                return Ok(());
            };
            match fs::metadata(parent) {
                Ok(found) if !found.is_dir() => reject(format!(
                    "cannot be created: `{}` is not a directory",
                    parent.display()
                )),
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                    reject(format!(
                        "cannot be created: directory `{}` does not exist",
                        parent.display()
                    ))
                }
                _ => Ok(()),
            }
        }
        // On Unix, a path that cannot be resolved cannot be opened either.
        // On Windows, devices such as `NUL` have no metadata but are writable.
        Err(e) if cfg!(unix) || e.kind() == ErrorKind::InvalidFilename => {
            reject(format!("cannot be used: {e}"))
        }
        Err(_) => Ok(()),
    }
}

fn already_exists(target: &Path) -> CliError {
    CliError::Usage(format!(
        "output file `{}` already exists; pass --force to overwrite it",
        target.display()
    ))
}

/// Sockets cannot be opened for writing, unlike pipes and devices.
#[cfg(unix)]
fn is_socket(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    metadata.file_type().is_socket()
}

#[cfg(not(unix))]
fn is_socket(_: &fs::Metadata) -> bool {
    false
}

/// Writes the report completely or, after an error, not at all. The target is
/// checked again, because it may have changed since the first check.
pub(crate) fn write(target: &Path, text: &str, force: bool) -> Result<(), CliError> {
    write_with(target, text, force, || ())
}

/// Tests use `before_publishing` to interfere when the new content is complete,
/// but not yet in its place.
fn write_with(
    target: &Path,
    text: &str,
    force: bool,
    before_publishing: impl FnOnce(),
) -> Result<(), CliError> {
    check_target(target, force)?;
    let result = if force {
        overwrite(target, text.as_bytes(), before_publishing)
    } else {
        create(target, text.as_bytes(), before_publishing)
    };
    result.map_err(|Failure { error, note }| {
        if error.kind() == ErrorKind::AlreadyExists && !force {
            return already_exists(target);
        }
        CliError::Io(format!(
            "cannot write `{}`: {error}{note}",
            target.display()
        ))
    })
}

/// Why the report was not written, and what this means for an existing file.
#[derive(Debug)]
struct Failure {
    error: io::Error,
    note: &'static str,
}

impl Failure {
    /// The existing file is as before.
    fn unchanged(error: io::Error) -> Self {
        let note = "; the existing file is unchanged";
        Self { error, note }
    }
}

/// There is no existing file.
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self { error, note: "" }
    }
}

/// Creates the report without ever replacing a file.
fn create(target: &Path, text: &[u8], before_publishing: impl FnOnce()) -> Result<(), Failure> {
    match fs::metadata(target) {
        Ok(_) => return Err(io::Error::from(ErrorKind::AlreadyExists).into()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        // Devices such as `NUL` on Windows.
        Err(_) => {
            let mut device = OpenOptions::new().write(true).open(target)?;
            if device.metadata().is_ok_and(|found| found.is_file()) {
                return Err(io::Error::from(ErrorKind::AlreadyExists).into());
            }
            return Ok(device.write_all(text)?);
        }
    }
    let report = Staged::new(&link_destination(target), text)?;
    before_publishing();
    Ok(report.create()?)
}

/// Creates or replaces the report.
fn overwrite(target: &Path, text: &[u8], before_publishing: impl FnOnce()) -> Result<(), Failure> {
    let file = link_destination(target);
    match fs::metadata(target) {
        Ok(found) if found.is_file() && !is_open_file(target) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let report = Staged::new(&file, text)?;
            before_publishing();
            return Ok(report.replace()?);
        }
        // Devices, pipes and open files are written directly.
        _ => return Ok(fs::write(target, text)?),
    }

    // Replacing needs only access to the directory. A file that is protected
    // against writing has to stay as it is nevertheless. `create`, because Linux
    // then also protects the files of other users in directories like `/tmp`.
    let mut writable = OpenOptions::new();
    writable.write(true).create(true).truncate(false);
    drop(writable.open(&file).map_err(Failure::unchanged)?);

    let report = match Staged::new(&file, text) {
        Ok(report) => report,
        Err(e) if cannot_be_replaced(&e) => return write_in_place(&file, |f| f.write_all(text)),
        Err(e) => return Err(Failure::unchanged(e)),
    };
    before_publishing();
    match report.replace() {
        Ok(()) => Ok(()),
        // On Windows, this usually means that another program has opened the
        // file. The user can close it, so the old report is not put at risk.
        Err(error) if cfg!(windows) && error.kind() == ErrorKind::PermissionDenied => {
            let note = "; it may be open in another program; the existing file is unchanged";
            Err(Failure { error, note })
        }
        Err(e) if cannot_be_replaced(&e) => write_in_place(&file, |f| f.write_all(text)),
        Err(e) => Err(Failure::unchanged(e)),
    }
}

/// Whether the directory does not permit a new file (missing permission,
/// read-only file system) or a replacement (sticky directory, file mounted into
/// a container). The file itself can be writable in all these cases.
fn cannot_be_replaced(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem | ErrorKind::ResourceBusy
    )
}

/// Whether the path stands for a file that a process has already opened, such
/// as `/dev/stdout` after a redirect. The process keeps using this file, so it
/// must not be replaced.
fn is_open_file(target: &Path) -> bool {
    cfg!(unix)
        && link_chain(target).any(|path| {
            let directory = path.parent().and_then(|dir| dir.canonicalize().ok());
            directory.is_some_and(|dir| {
                dir == Path::new("/dev") || dir == Path::new("/dev/fd") || dir.starts_with("/proc")
            })
        })
}

/// Overwrites a file that cannot be replaced, and restores the old content after
/// an error. Until it is done, readers see an incomplete report, and it stays
/// incomplete if the process is killed.
fn write_in_place(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), Failure> {
    // Not every file that can be written can be read.
    let old = fs::read(path);
    let mut file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(Failure::unchanged)?;
    refill(&mut file, write).map_err(|error| {
        let restored = old.is_ok_and(|old| refill(&mut file, |f| f.write_all(&old)).is_ok());
        let note = if restored {
            "; the previous content was restored"
        } else {
            "; the file is incomplete, and its previous content is lost"
        };
        Failure { error, note }
    })
}

/// Cuts the file only at the end, which keeps the disk space of the old content
/// available for restoring it.
fn refill(file: &mut File, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    file.rewind()?;
    write(file)?;
    let end = file.stream_position()?;
    file.set_len(end)?;
    sync(file)
}

/// A file that can be compared with others by identity.
struct ExistingFile {
    handle: Option<Handle>,
    canonical: Option<PathBuf>,
}

impl ExistingFile {
    fn new(path: &Path) -> Self {
        Self {
            handle: Handle::from_path(path).ok(),
            canonical: path.canonicalize().ok(),
        }
    }

    /// Whether `other` is the same file. If one of the two cannot be opened,
    /// for example because of its permissions, the resolved paths decide;
    /// they do not reveal hard links.
    fn is(&self, other: &Path) -> bool {
        match (&self.handle, Handle::from_path(other)) {
            (Some(handle), Ok(other)) => *handle == other,
            _ => self.canonical.is_some() && self.canonical == other.canonicalize().ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(result: Result<(), CliError>) -> String {
        match result {
            Err(CliError::Usage(message)) => message,
            other => panic!("expected a usage error, got {other:?}"),
        }
    }

    #[test]
    fn usable_targets_are_accepted_and_not_touched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let new = dir.path().join("new.json");
        for force in [false, true] {
            check_target(&new, force).expect("new file");
        }
        assert!(!new.exists());

        let old = dir.path().join("old.json");
        fs::write(&old, "old").expect("write");
        assert!(message(check_target(&old, false)).contains("already exists; pass --force"));
        check_target(&old, true).expect("replaceable file");
        assert_eq!(fs::read_to_string(&old).expect("read"), "old");
    }

    #[test]
    fn unusable_targets_are_rejected_also_with_force() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("file"), "").expect("write");
        for (target, reason) in [
            ("", "is a directory"),
            ("missing/report.json", "does not exist"),
            ("missing/deeper/report.json", "does not exist"),
            ("file/report.json", "is not a directory"),
        ] {
            for force in [false, true] {
                let message = message(check_target(&dir.path().join(target), force));
                assert!(message.contains(reason), "{target}: {message}");
            }
        }
        let long = dir.path().join("n".repeat(300));
        assert!(message(check_target(&long, true)).contains("cannot be used"));
    }

    fn io_message(result: Result<(), CliError>) -> String {
        match result {
            Err(CliError::Io(message)) => message,
            other => panic!("expected an I/O error, got {other:?}"),
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).expect("read")
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).expect("directory").count()
    }

    #[test]
    fn a_file_that_appears_after_the_checks_is_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("report.json");
        let appear = || fs::write(&target, "from another process").expect("write");

        // Between the first check and writing.
        check_target(&target, false).expect("new file");
        appear();
        assert!(message(write(&target, "report", false)).contains("already exists"));
        assert_eq!(read(&target), "from another process");

        // After every check, immediately before the report gets its name.
        fs::remove_file(&target).expect("remove");
        assert!(message(write_with(&target, "report", false, appear)).contains("already exists"));
        assert_eq!(read(&target), "from another process");
        assert_eq!(entries(dir.path()), 1);

        // With --force, it is replaced.
        fs::remove_file(&target).expect("remove");
        write_with(&target, "report", true, appear).expect("replaced");
        assert_eq!(read(&target), "report");
        assert_eq!(entries(dir.path()), 1);
    }

    #[test]
    fn a_failed_replacement_leaves_no_trace() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("report.json");
        fs::write(&target, "old").expect("write");
        let moved = dir.path().join("moved.json");
        let result = write_with(&target, "report", true, || {
            // A directory with content takes the place of the file.
            fs::rename(&target, &moved).expect("rename");
            fs::create_dir(&target).expect("directory");
            fs::write(target.join("inner"), "").expect("write");
        });
        assert!(io_message(result).contains("the existing file is unchanged"));
        assert_eq!(read(&moved), "old");
        assert_eq!(entries(&target), 1);
        assert_eq!(entries(dir.path()), 2);
    }

    #[test]
    fn a_file_written_in_place_is_restored_after_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("report.json");
        for old in ["", "old", "an old report that is longer than the new one"] {
            fs::write(&target, old).expect("write");
            let failure = write_in_place(&target, |file| {
                file.write_all(b"incomplete")?;
                Err(ErrorKind::StorageFull.into())
            })
            .expect_err("simulated error");
            assert_eq!(failure.note, "; the previous content was restored");
            assert_eq!(read(&target), old);

            write_in_place(&target, |file| file.write_all(b"new report")).expect("written");
            assert_eq!(read(&target), "new report");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_null_device_stays_usable() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(&dir.path().join("NUL"), "report", false).expect("NUL");
    }

    #[cfg(unix)]
    #[test]
    fn devices_and_sockets() {
        let null = Path::new("/dev/null");
        assert!(message(check_target(null, false)).contains("already exists"));
        write(null, "report", true).expect("/dev/null");

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("socket");
        #[expect(
            clippy::disallowed_types,
            reason = "the simplest way to create a socket file, which is no usable target"
        )]
        let _listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        assert!(message(check_target(&socket, true)).contains("is a socket"));
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_to_missing_files_are_followed() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let link = |name: &str, destination: &str| {
            let path = dir.path().join(name);
            symlink(destination, &path).expect("symbolic link");
            path
        };
        let unusable = link("unusable", "missing/report.json");
        assert!(message(check_target(&unusable, true)).contains("does not exist"));
        let circular = link("circular", "circular");
        assert!(message(check_target(&circular, true)).contains("cannot be used"));

        link("inner", "report.json");
        let usable = link("usable", "inner");
        write(&usable, "report", false).expect("creates the destination");
        let report = dir.path().join("report.json");
        assert_eq!(read(&report), "report");

        write(&usable, "newer", true).expect("replaces the destination");
        assert_eq!(read(&report), "newer");
        for link in [&usable, &dir.path().join("inner")] {
            assert!(link.is_symlink());
        }
    }

    /// `/dev/stdout` after a redirect to a file stands for this file, which the
    /// shell has opened and may continue to write.
    #[cfg(unix)]
    #[test]
    fn open_files_are_not_replaced() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;

        let mut opened = tempfile::NamedTempFile::new().expect("tempfile");
        let descriptor = PathBuf::from(format!("/dev/fd/{}", opened.as_file().as_raw_fd()));
        assert!(is_open_file(&descriptor));
        assert!(!is_open_file(opened.path()));
        let before = opened.as_file().metadata().expect("metadata").ino();
        write(&descriptor, "report", true).expect("written");
        assert_eq!(fs::metadata(opened.path()).expect("file").ino(), before);
        opened.as_file_mut().rewind().expect("rewind");
        let content = io::read_to_string(opened.as_file()).expect("read");
        assert_eq!(content, "report");
    }

    /// Runs as an ordinary user or as root, who ignores permissions.
    #[cfg(unix)]
    #[test]
    fn protected_files_and_directories() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let dir = tempfile::tempdir().expect("tempdir");
        let chmod = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("chmod");
        };
        let target = dir.path().join("report.json");
        fs::write(&target, "old").expect("write");
        chmod(&target, 0o444);
        if OpenOptions::new().write(true).open(&target).is_ok() {
            eprintln!("not tested: this user may write protected files");
            return;
        }
        let message = io_message(write(&target, "report", true));
        assert!(
            message.contains("the existing file is unchanged"),
            "{message}"
        );
        assert_eq!(read(&target), "old");

        // No new file is possible, but the existing one can be written.
        chmod(&target, 0o600);
        chmod(dir.path(), 0o555);
        let before = fs::metadata(&target).expect("file").ino();
        let result = write(&target, "report", true);
        let new = write(&dir.path().join("new.json"), "report", false);
        chmod(dir.path(), 0o755);
        result.expect("written in place");
        io_message(new);
        assert_eq!(read(&target), "report");
        assert_eq!(fs::metadata(&target).expect("file").ino(), before);
        assert_eq!(entries(dir.path()), 1);
    }

    #[cfg(windows)]
    #[test]
    fn read_only_files_stay_as_they_are() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("report.json");
        fs::write(&target, "old").expect("write");
        let writable = fs::metadata(&target).expect("file").permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&target, read_only).expect("read-only");
        let message = io_message(write(&target, "report", true));
        fs::set_permissions(&target, writable).expect("writable");
        assert!(
            message.contains("the existing file is unchanged"),
            "{message}"
        );
        assert_eq!(read(&target), "old");
        assert_eq!(entries(dir.path()), 1);
    }
}
