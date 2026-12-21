use madrguard_core::Report;
use serde::Serialize;

use super::{Counts, RenderContext, Renderer};

/// Version of the JSON report schema. Incremented on breaking changes.
pub const SCHEMA_VERSION: u32 = 1;

/// Structured JSON output. Paths are project-relative.
#[derive(Debug)]
pub struct Json;

#[derive(Serialize)]
struct Output<'a> {
    schema_version: u32,
    tool: Tool,
    summary: Summary,
    #[serde(flatten)]
    report: &'a Report,
}

#[derive(Serialize)]
struct Tool {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct Summary {
    #[serde(flatten)]
    counts: Counts,
    skipped: usize,
    failures: usize,
    fixes_applied: usize,
    fail_on: madrguard_core::Severity,
}

impl Renderer for Json {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let output = Output {
            schema_version: SCHEMA_VERSION,
            tool: Tool {
                name: "madrguard",
                version: env!("CARGO_PKG_VERSION"),
            },
            summary: Summary {
                counts: Counts::of(report),
                skipped: report.skipped.len(),
                failures: report.failures.len(),
                fixes_applied: ctx.fixes_applied,
                fail_on: ctx.fail_on,
            },
            report,
        };
        let mut text = serde_json::to_string_pretty(&output)
            .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
        text.push('\n');
        text
    }
}
