use super::{front_matter, lines};
use crate::diagnostics::{Fix, Severity};
use crate::formats::yaml::{ScalarKind, Scalars, scalars};
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG203",
        name: "front-matter-trailing-whitespace",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Front matter lines must not end with whitespace",
        description: "Reports spaces and tabs at the end of front matter lines (yamllint `trailing-spaces`). The fix removes them, except inside literal and folded block scalars, where the whitespace would be part of the value. There is also no fix if removing the whitespace could change a value in another way, for example after a backslash in a double-quoted text.",
        rationale: "Trailing whitespace is invisible noise that causes spurious diffs.",
        valid_example: "---\nstatus: accepted\n---",
        invalid_example: "---\nstatus: accepted   \n---",
        madrlint: &[],
        fixable: true,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(fm) = front_matter(ctx, sink) else {
        return;
    };
    let text = ctx.source.text();
    let mut scalars_of_text = None;
    for line in lines(text, fm.content_span, sink) {
        let content = ctx.source.slice(line);
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() == content.len() {
            continue;
        }
        let span = Span::new(line.start + trimmed.len(), line.end);
        let scalars = scalars_of_text.get_or_insert_with(|| {
            scalars(ctx.source.slice(fm.content_span), fm.content_span.start)
        });
        let finding = ctx.finding(span, "trailing whitespace in front matter");
        sink.report(match obstacle(text, line.start, span, scalars) {
            Obstacle::None => {
                finding
                    .help(REMOVE)
                    .fix(Fix::replace("remove trailing whitespace", span, ""))
            }
            Obstacle::BlockScalar => finding.help(REMOVE),
            Obstacle::Other(reason) => finding.help(format!(
                "change this by hand: without the whitespace, {reason}"
            )),
        });
    }
}

const REMOVE: &str = "remove the whitespace at the end of the line";

/// Why the whitespace cannot be removed automatically.
enum Obstacle {
    None,
    /// It is part of a literal or folded block scalar.
    BlockScalar,
    /// What could happen without it, and how to avoid that.
    Other(&'static str),
}

/// What prevents removing `whitespace` from the end of the line that starts at
/// `line_start`. YAML ignores all other whitespace at line ends.
fn obstacle(text: &str, line_start: usize, whitespace: Span, scalars: &Scalars) -> Obstacle {
    let at = whitespace.start;
    let next = scalars.found.partition_point(|(_, span)| span.start <= at);
    let scalar = next.checked_sub(1).map(|last| scalars.found[last]);
    let within = match scalar {
        Some((ScalarKind::Literal | ScalarKind::Folded, span)) if at <= span.end => {
            return Obstacle::BlockScalar;
        }
        // The line end is part of the scalar, not after it.
        Some((kind, span)) if whitespace.end < span.end => Some(kind),
        _ => None,
    };
    let unknown = at > scalars.known_to;
    let content = &text[line_start..at];
    // YAML ends a line also at a lone carriage return. The number of lines
    // matters in scalars and after comments.
    if content.ends_with('\r')
        && text[whitespace.end..].starts_with('\n')
        && (within.is_some() || unknown || content.contains('#'))
    {
        return Obstacle::Other(
            "the carriage return before it and the line feed after it become one line ending; \
             first replace the carriage return with a line feed",
        );
    }
    let backslashes = content.len() - content.trim_end_matches('\\').len();
    if backslashes % 2 == 1 && (within == Some(ScalarKind::DoubleQuoted) || unknown) {
        return Obstacle::Other(if text[at..].starts_with('\t') {
            "the backslash before it could escape the line ending instead; write `\\t` instead of \
             the backslash and the whitespace"
        } else {
            "the backslash before it could escape the line ending instead; write `\\x20` instead \
             of the backslash and the whitespace"
        });
    }
    Obstacle::None
}

#[cfg(test)]
mod tests {
    use crate::diagnostics::apply_fixes;
    use crate::rules::testing::{VALID_MADR, positions, run};

    #[test]
    fn valid() {
        assert!(run("MG203", VALID_MADR).is_empty());
        assert!(
            run("MG203", "# T   \n").is_empty(),
            "body whitespace is MG402's job"
        );
    }

    #[test]
    fn reports_and_fixes() {
        let text = "---\nstatus: accepted  \ndate: 2024-01-01\t\r\n---\n# T\n";
        let d = run("MG203", text);
        assert_eq!(positions(&d), vec![(2, 17), (3, 17)]);
        let fixed = apply_fixes(text, d.iter().filter_map(|d| d.fix.as_ref()));
        assert_eq!(
            fixed.text,
            "---\nstatus: accepted\ndate: 2024-01-01\r\n---\n# T\n"
        );
        assert!(run("MG203", &fixed.text).is_empty());
    }

    #[test]
    fn no_fix_inside_block_scalar() {
        let text = "---\nnotes: |\n  line  \n---\n# T\n";
        let d = run("MG203", text);
        assert_eq!(d.len(), 1);
        assert!(d[0].fix.is_none());
    }

    fn front_matter(yaml: &str) -> String {
        format!("---\n{yaml}\n---\n# T\n")
    }

    #[test]
    fn no_fix_that_changes_a_value() {
        for (yaml, line, reason) in [
            ("text: \"x\\ \n  y\"", 2, "write `\\x20`"),
            ("text: \"x\\\t \n  y\"", 2, "write `\\t`"),
            ("text: \"x\\\\\\ \r\n  y\"", 2, "write `\\x20`"),
            ("\"x\\ \n  y", 2, "write `\\x20`"),
            ("a: b\rc: \"x\\ \n  y\"", 2, "write `\\x20`"),
            ("a: b\r \n  c", 2, "replace the carriage return"),
            // Block scalars that are not in the parsed value, or elsewhere.
            ("a: b\rc: |\n  x \n", 3, "remove"),
            ("a: b\n--- |\n  x \n", 4, "remove"),
            ("a: |\n  x \nb: c\nd: [", 3, "remove"),
        ] {
            let d = run("MG203", &front_matter(yaml));
            assert_eq!(d.len(), 1, "{yaml:?}");
            assert_eq!(positions(&d)[0].0, line, "{yaml:?}");
            assert!(d[0].fix.is_none(), "{yaml:?}");
            let help = d[0].help.as_deref().unwrap_or_default();
            assert!(help.contains(reason), "{yaml:?}: {help}");
        }
        assert_eq!(
            run("MG203", &front_matter("text: \"x\\ \n  y\""))[0]
                .help
                .as_deref(),
            Some(
                "change this by hand: without the whitespace, the backslash before it could \
                 escape the line ending instead; write `\\x20` instead of the backslash and the \
                 whitespace"
            )
        );
    }

    #[test]
    fn the_advice_keeps_the_value() {
        use crate::formats::yaml::events;
        for (before, after) in [
            ("\"x\\ \n  y\"", "\"x\\x20\n  y\""),
            ("\"x\\\t \n  y\"", "\"x\\t\n  y\""),
            ("a\r \nb", "a\n\nb"),
        ] {
            assert_eq!(events(before), events(after), "{before:?}");
        }
    }

    #[test]
    fn similar_lines_are_fixed() {
        for yaml in [
            "path: C:\\ \n",
            "path: 'C:\\ \n  x'",
            "path: \"C:\\\\ \n  x\"",
            "a: b # \"\\ \n",
            "a: \"x \n   \n  y\" \nb: [c, \n  d] \n\t\ne: \n  - f \n",
            "a: b\r \r\nc: d",
            "a: b\r \nc: d",
            "a: \"b\" # C:\\ \nc: d",
            // Invalid YAML.
            "a: [b \nc: d \n",
            "a: C:\\ \nb: [",
        ] {
            let d = run("MG203", &front_matter(yaml));
            assert!(
                !d.is_empty() && d.iter().all(|d| d.fix.is_some()),
                "{yaml:?}"
            );
        }
    }
}
