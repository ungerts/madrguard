//! Report renderers.
//!
//! Each output format implements [`Renderer`]. Renderers are pure: they turn
//! a [`Report`] into a string and never print. Adding a format means adding
//! one implementation and one [`CheckFormat`] variant; structured formats
//! (JSON, SARIF, GitLab) serialize mappings defined in `madrguard_core::output`.

mod errorformat;
mod github;
mod gitlab;
mod human;
mod json;
pub mod rules;
mod sarif;

use std::path::Path;

use madrguard_core::{RelPath, Report, Severity, Workspace};

use crate::cli::CheckFormat;
use madrguard_fs::display::{at_line_start, on_one_line};
use madrguard_fs::project::to_abs;

/// Information renderers need besides the report.
#[derive(Debug)]
pub struct RenderContext<'a> {
    /// Project root.
    pub root: &'a Path,
    /// The project root's path within its Git repository.
    pub project_dir: &'a RelPath,
    /// Current directory, for display paths.
    pub cwd: &'a Path,
    /// The analyzed workspace, for source excerpts.
    pub workspace: &'a Workspace,
    /// Failure threshold.
    pub fail_on: Severity,
    /// Suppress summary output.
    pub quiet: bool,
    /// List skipped checks.
    pub verbose: bool,
    /// Number of fixes applied by `--fix`.
    pub fixes_applied: usize,
    /// Whether `--fix` could not write a document.
    pub fixes_failed: bool,
    /// Whether no applicable check could be performed
    /// ([`madrguard_core::Analysis::all_skipped`]).
    pub all_skipped: bool,
}

impl RenderContext<'_> {
    /// Path as shown to humans and CI systems: relative to the current
    /// directory when possible, with `/` separators.
    ///
    /// Not escaped: formats without an escaping of their own use
    /// `shown_path`.
    #[must_use]
    pub fn display_path(&self, path: &RelPath) -> String {
        let absolute = to_abs(self.root, path);
        match absolute.strip_prefix(self.cwd) {
            Ok(relative) if !relative.as_os_str().is_empty() => relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
            _ => absolute.to_string_lossy().replace('\\', "/"),
        }
    }

    /// [`Self::display_path`], escaped as in [`madrguard_fs::display`].
    #[must_use]
    pub(crate) fn shown_path(&self, path: &RelPath) -> String {
        on_one_line(&self.display_path(path))
    }

    /// [`Self::shown_path`] for the start of a line.
    pub(crate) fn leading_path(&self, path: &RelPath) -> String {
        at_line_start(self.shown_path(path))
    }
}

/// A report renderer.
pub trait Renderer {
    /// Renders the complete output.
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String;
}

/// The renderer for a format.
#[must_use]
pub fn renderer(format: CheckFormat) -> Box<dyn Renderer> {
    match format {
        CheckFormat::Human => Box::new(human::Human),
        CheckFormat::Json => Box::new(json::Json),
        CheckFormat::GithubActions => Box::new(github::GithubActions),
        CheckFormat::Errorformat => Box::new(errorformat::Errorformat),
        CheckFormat::Sarif => Box::new(sarif::Sarif),
        CheckFormat::Gitlab => Box::new(gitlab::Gitlab),
    }
}

/// Whether reports in this format contain the inputs that could not be
/// analyzed. If not, the caller has to report them elsewhere.
pub(crate) fn contains_failures(format: CheckFormat) -> bool {
    match format {
        CheckFormat::Human
        | CheckFormat::Json
        | CheckFormat::GithubActions
        | CheckFormat::Errorformat
        | CheckFormat::Sarif => true,
        CheckFormat::Gitlab => false,
    }
}

pub use madrguard_core::output::Counts;
