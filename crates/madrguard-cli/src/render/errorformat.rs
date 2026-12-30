use std::fmt::Write as _;

use madrguard_core::Report;
use madrguard_fs::display::text_on_one_line;

use super::{RenderContext, Renderer};

/// One line per finding, compatible with Vim's `errorformat`
/// (`%f:%l:%c: %t%*[a-z]: %m`) and most editors' problem matchers:
///
/// ```text
/// docs/decisions/0001-x.md:3:1: error: [MG109] `B` is a second level 1 heading
/// ```
#[derive(Debug)]
pub struct Errorformat;

impl Renderer for Errorformat {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let mut out = String::new();
        for d in &report.diagnostics {
            let (line, column) = d.location.start.map_or((1, 1), |p| (p.line, p.column));
            let _ = writeln!(
                out,
                "{}:{line}:{column}: {}: [{}] {}",
                ctx.leading_path(&d.location.path),
                d.severity,
                d.rule_id,
                text_on_one_line(&d.message.replace('\n', " "))
            );
        }
        for failure in &report.failures {
            let path = failure
                .path
                .as_ref()
                .map_or_else(|| "madrguard".to_owned(), |p| ctx.leading_path(p));
            let _ = writeln!(
                out,
                "{path}:1:1: error: {}",
                text_on_one_line(&failure.message.replace('\n', " "))
            );
        }
        out
    }
}
