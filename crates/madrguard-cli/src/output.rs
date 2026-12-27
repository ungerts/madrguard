//! Protection of input files against being replaced by the report.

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
