//! Report renderers.
//!
//! Each output format implements [`Renderer`]. Renderers are pure: they turn
//! a [`Report`] into a string and never print. Adding a format (for example
//! SARIF) means adding one implementation and one [`CheckFormat`] variant.

mod errorformat;
mod github;
mod human;
mod json;
pub mod rules;

use std::path::Path;

use madrguard_core::{RelPath, Report, Severity, Workspace};

use crate::cli::CheckFormat;
use crate::project::to_abs;

/// Information renderers need besides the report.
#[derive(Debug)]
pub struct RenderContext<'a> {
    /// Project root.
    pub root: &'a Path,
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
}

impl RenderContext<'_> {
    /// Path as shown to humans and CI systems: relative to the current
    /// directory when possible, with `/` separators.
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
    }
}

/// Counts of diagnostics by severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Counts {
    /// Errors.
    pub errors: usize,
    /// Warnings.
    pub warnings: usize,
    /// Infos.
    pub infos: usize,
    /// Diagnostics with a safe fix.
    pub fixable: usize,
}

impl Counts {
    /// Counts the diagnostics of a report.
    #[must_use]
    pub fn of(report: &Report) -> Self {
        let mut counts = Self::default();
        for d in &report.diagnostics {
            match d.severity {
                Severity::Error => counts.errors += 1,
                Severity::Warning => counts.warnings += 1,
                Severity::Info => counts.infos += 1,
            }
            if d.fix.is_some() {
                counts.fixable += 1;
            }
        }
        counts
    }
}
