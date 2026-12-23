use madrguard_core::Report;
use madrguard_core::output::gitlab::GitlabReport;

use super::{RenderContext, Renderer};

/// GitLab Code Quality report. Paths are relative to the Git repository.
/// The format has no place for operational failures; the command prints them
/// to stderr.
#[derive(Debug)]
pub struct Gitlab;

impl Renderer for Gitlab {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let output = GitlabReport::new(report, ctx.project_dir);
        let mut text = serde_json::to_string_pretty(&output)
            .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        text.push('\n');
        text
    }
}
