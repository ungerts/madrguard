use std::fmt::Write as _;

use madrguard_core::{Report, Severity};

use super::{RenderContext, Renderer};

/// GitHub Actions workflow commands, rendered as annotations on pull requests.
/// GitHub reads their paths relative to the root of the Git repository.
#[derive(Debug)]
pub struct GithubActions;

impl Renderer for GithubActions {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let mut out = String::new();
        for d in &report.diagnostics {
            let level = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "notice",
            };
            let mut props = format!("file={}", property(&ctx.repository_path(&d.location.path)));
            if let Some(start) = d.location.start {
                let _ = write!(props, ",line={},col={}", start.line, start.column);
                if let Some(end) = d.location.end {
                    let _ = write!(props, ",endLine={}", end.line);
                    if end.line == start.line {
                        let _ = write!(props, ",endColumn={}", end.column);
                    }
                }
            }
            let _ = write!(
                props,
                ",title={}",
                property(&format!("{} {}", d.rule_id, d.rule_name))
            );
            let mut message = d.message.clone();
            if let Some(help) = &d.help {
                let _ = write!(message, "\nhelp: {help}");
            }
            let _ = writeln!(out, "::{level} {props}::{}", data(&message));
        }
        for failure in &report.failures {
            let file = failure
                .path
                .as_ref()
                .map(|p| format!(" file={}", property(&ctx.repository_path(p))))
                .unwrap_or_default();
            let _ = writeln!(out, "::error{file}::{}", data(&failure.message));
        }
        out
    }
}

/// Escapes a workflow command message.
fn data(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Escapes a workflow command property value.
fn property(value: &str) -> String {
    data(value).replace(':', "%3A").replace(',', "%2C")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaping() {
        assert_eq!(data("50%\nnext"), "50%25%0Anext");
        assert_eq!(property("a:b,c"), "a%3Ab%2Cc");
    }
}
