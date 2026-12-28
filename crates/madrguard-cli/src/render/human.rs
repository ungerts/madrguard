use std::fmt::Write as _;

use madrguard_core::Report;
use madrguard_core::diagnostics::{Diagnostic, Location};

use super::{Counts, RenderContext, Renderer};

/// Human-readable output with source excerpts.
#[derive(Debug)]
pub struct Human;

impl Renderer for Human {
    fn render(&self, report: &Report, ctx: &RenderContext<'_>) -> String {
        let mut out = String::new();
        for d in &report.diagnostics {
            render_diagnostic(&mut out, d, ctx);
        }
        for failure in &report.failures {
            let path = failure
                .path
                .as_ref()
                .map(|p| format!("{}: ", ctx.display_path(p)))
                .unwrap_or_default();
            let _ = writeln!(out, "{path}failure: {}\n", failure.message);
        }
        if ctx.verbose {
            for skip in &report.skipped {
                let _ = writeln!(
                    out,
                    "{}: skipped {}: {}",
                    position(&skip.location, ctx),
                    skip.rule_id,
                    skip.reason
                );
            }
            if !report.skipped.is_empty() {
                out.push('\n');
            }
        }
        if !ctx.quiet {
            summary(&mut out, report, ctx);
        }
        out
    }
}

fn position(location: &Location, ctx: &RenderContext<'_>) -> String {
    let path = ctx.display_path(&location.path);
    match location.start {
        Some(start) => format!("{path}:{}:{}", start.line, start.column),
        None => path,
    }
}

fn render_diagnostic(out: &mut String, d: &Diagnostic, ctx: &RenderContext<'_>) {
    let _ = writeln!(
        out,
        "{}: {}[{}] {}",
        position(&d.location, ctx),
        d.severity,
        d.rule_id,
        d.message
    );
    if let Some(snippet) = snippet(&d.location, ctx) {
        out.push_str(&snippet);
    }
    for related in &d.related {
        let _ = writeln!(
            out,
            "   = note: {} ({})",
            related.message,
            position(&related.location, ctx)
        );
    }
    if let Some(explanation) = &d.explanation {
        let _ = writeln!(out, "   = note: {explanation}");
    }
    if let Some(help) = &d.help {
        let _ = writeln!(out, "   = help: {help}");
    }
    if d.fix.is_some() {
        let _ = writeln!(out, "   = fix available (run with --fix)");
    }
    let _ = writeln!(out, "   = rule: {} ({})", d.rule_name, d.rule_id);
    out.push('\n');
}

/// The first line of the location with a caret marker.
fn snippet(location: &Location, ctx: &RenderContext<'_>) -> Option<String> {
    let (start, end) = (location.start?, location.end?);
    let source = ctx.workspace.source(&location.path)?;
    let line_span = source.line_index().line_span(source.text(), start.line)?;
    let line = source.slice(line_span);
    if line.trim().is_empty() {
        return None;
    }
    let width = if end.line == start.line {
        end.column.saturating_sub(start.column).max(1)
    } else {
        line.chars().count().saturating_sub(start.column - 1).max(1)
    };
    let number = start.line.to_string();
    let pad = " ".repeat(number.len());
    let indent: String = line
        .chars()
        .take(start.column - 1)
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect();
    Some(format!(
        "{pad} |\n{number} | {line}\n{pad} | {indent}{}\n",
        "^".repeat(width)
    ))
}

fn summary(out: &mut String, report: &Report, ctx: &RenderContext<'_>) {
    let counts = Counts::of(report);
    let total = report.diagnostics.len();
    if ctx.fixes_applied > 0 {
        let _ = writeln!(
            out,
            "Fixed {} problem{}.",
            ctx.fixes_applied,
            plural(ctx.fixes_applied)
        );
    }
    if total == 0 {
        let _ = writeln!(out, "{}", result_without_findings(report, ctx));
    } else {
        let _ = writeln!(
            out,
            "Found {total} problem{} ({} error{}, {} warning{}, {} info) in {} document{} checked.",
            plural(total),
            counts.errors,
            plural(counts.errors),
            counts.warnings,
            plural(counts.warnings),
            counts.infos,
            report.documents_checked,
            plural(report.documents_checked)
        );
        if counts.fixable > 0 {
            let _ = writeln!(out, "{} fixable with --fix.", counts.fixable);
        }
    }
    if !report.skipped.is_empty() && !ctx.verbose {
        let _ = writeln!(
            out,
            "{} check{} could not be performed (use --verbose to list them).",
            report.skipped.len(),
            plural(report.skipped.len())
        );
    }
    if !report.failures.is_empty() {
        let _ = writeln!(
            out,
            "{} input{} could not be analyzed.",
            report.failures.len(),
            plural(report.failures.len())
        );
    }
}

/// The result line of a report without findings. Success is only claimed if
/// every input was analyzed, no check was skipped and every fix was written.
fn result_without_findings(report: &Report, ctx: &RenderContext<'_>) -> String {
    let documents = report.documents_checked;
    if documents == 0 {
        return "No documents checked.".to_owned();
    }
    if ctx.all_skipped {
        return format!(
            "No applicable check could be performed ({documents} document{}).",
            plural(documents)
        );
    }
    let complete = report.failures.is_empty() && report.skipped.is_empty() && !ctx.fixes_failed;
    let result = if complete {
        "All checks passed"
    } else {
        "No problems found"
    };
    format!(
        "{result} ({documents} document{} checked).",
        plural(documents)
    )
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use madrguard_core::{RelPath, Severity, Workspace};

    use super::*;

    /// Without findings, for example because somebody else changed the
    /// document while it was fixed.
    #[test]
    fn a_failed_fix_is_no_success() {
        let report = Report {
            documents_checked: 1,
            ..Report::default()
        };
        let render = |fixes_failed| {
            let ctx = RenderContext {
                root: Path::new("."),
                project_dir: &RelPath::root(),
                cwd: Path::new("."),
                workspace: &Workspace::new(),
                fail_on: Severity::Warning,
                quiet: false,
                verbose: false,
                fixes_applied: 0,
                fixes_failed,
                all_skipped: false,
            };
            Human.render(&report, &ctx)
        };
        assert_eq!(render(false), "All checks passed (1 document checked).\n");
        assert_eq!(render(true), "No problems found (1 document checked).\n");
    }
}
