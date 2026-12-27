//! The report file: checks of the `--output` target and writing.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use madrguard_core::Linter;
use madrguard_fs::load::{self, Inputs};
use madrguard_fs::project::{self, Project};
use same_file::Handle;

use crate::CliError;

/// Rejects an output target that is one of the files this run reads: the
/// active configuration, a checked document, or a document read to check
/// links to its headings. Files are compared by identity, so other spellings
/// of the path, symbolic links and hard links are recognized as well.
///
/// `unnamed_stdin` states that the only input is standard input without
/// `--stdin-filename`; its placeholder path does not stand for a file.
pub(crate) fn reject_input_as_target(
    target: &Path,
    project: &Project,
    inputs: &Inputs,
    linter: &Linter,
    unnamed_stdin: bool,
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
    if !unnamed_stdin && inputs.files.values().any(|file| target_file.is(file)) {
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
        Ok(_) if !force => reject("already exists; pass --force to overwrite it".into()),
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

/// Follows a symbolic link whose destination does not exist: writing to the
/// link creates the destination. Other paths are returned unchanged.
fn link_destination(path: &Path) -> PathBuf {
    // Longer chains are rejected by the operating systems.
    const MAX_LINKS: usize = 64;
    let mut file = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let Ok(next) = fs::read_link(&file) else {
            break;
        };
        file.pop();
        file.push(next);
    }
    file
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

/// Writes the report. The target is checked again, because it may have
/// changed since the first check.
pub(crate) fn write(target: &Path, text: &str, force: bool) -> Result<(), CliError> {
    check_target(target, force)?;
    fs::write(target, text)
        .map_err(|e| CliError::Io(format!("cannot write `{}`: {e}", target.display())))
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

    #[test]
    fn the_target_is_checked_again_when_the_report_is_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("report.json");
        check_target(&target, false).expect("new file");
        fs::write(&target, "from another process").expect("write");
        assert!(message(write(&target, "report", false)).contains("already exists"));
        let content = fs::read_to_string(&target).expect("read");
        assert_eq!(content, "from another process");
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
        let content = fs::read_to_string(dir.path().join("report.json")).expect("read");
        assert_eq!(content, "report");
    }
}
