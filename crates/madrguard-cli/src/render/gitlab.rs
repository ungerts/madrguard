use madrguard_core::output::gitlab::GitlabReport;
use madrguard_core::{RelPath, Report};

use super::{RenderContext, Renderer};

/// GitLab Code Quality report. Paths are relative to the Git repository.
/// The format has no place for operational failures; the command prints them
/// to stderr.
#[derive(Debug)]
pub struct Gitlab;

impl Renderer for Gitlab {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let output = GitlabReport::new(report, ctx.project_dir.unwrap_or(&RelPath::root()));
        let mut text = serde_json::to_string_pretty(&output)
            .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        text.push('\n');
        text
    }
}
