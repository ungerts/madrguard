use madrguard_core::Report;
use madrguard_core::output::ReportOutput;

use super::{RenderContext, Renderer};

/// Structured JSON output. Paths are project-relative.
#[derive(Debug)]
pub struct Json;

impl Renderer for Json {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let output = ReportOutput::new(report, ctx.fail_on, ctx.fixes_applied);
        let mut text = serde_json::to_string_pretty(&output)
            .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        text.push('\n');
        text
    }
}
