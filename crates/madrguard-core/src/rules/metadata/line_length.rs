use super::{front_matter, lines};
use crate::diagnostics::Severity;
use crate::rules::{
    Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, RuleOption, Sink,
};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG204",
        name: "front-matter-line-length",
        category: Category::Metadata,
        default_severity: Severity::Warning,
        formats: MADR_ONLY,
        summary: "Front matter lines must not be too long",
        description: "Reports front matter lines longer than the configured maximum (default 80 characters, like yamllint `line-length`). As in yamllint, lines whose value is a single word without spaces, such as a long URL, are allowed.",
        rationale: "Short lines keep metadata readable in diffs and terminals.",
        valid_example: "---\ndecision-makers:\n  - Alice Example\n  - Bob Example\n---",
        invalid_example: "---\ndecision-makers: [Alice Example, Bob Example, Carol Example, Dave Example, Erin Example]\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "metadata.max_line_length",
            description: "Maximum line length in characters (default 80).",
        }],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(fm) = front_matter(ctx, sink) else {
        return;
    };
    let max = ctx.config.metadata.max_line_length;
    for line in lines(ctx.source.text(), fm.content_span, sink) {
        let content = ctx.source.slice(line);
        let length = content.chars().count();
        if length <= max || is_non_breakable(content) {
            continue;
        }
        let cut = content
            .char_indices()
            .nth(max)
            .map_or(content.len(), |(i, _)| i);
        sink.report(
            ctx.finding(
                Span::new(line.start + cut, line.end),
                format!("front matter line is {length} characters long (maximum {max})"),
            )
            .help("wrap the value, for example by using a block sequence"),
        );
    }
}

/// A line consisting of a key and/or list marker followed by one word.
fn is_non_breakable(line: &str) -> bool {
    let mut value = line.trim_start().trim_start_matches("- ");
    if let Some((key, rest)) = value.split_once(": ")
        && !key.contains(' ')
    {
        value = rest;
    }
    !value.trim().contains([' ', '\t'])
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{VALID_MADR, path, positions, run, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn valid() {
        assert!(run("MG204", VALID_MADR).is_empty());
        let url = format!(
            "---\nlink: https://example.org/{}\n---\n# T\n",
            "a".repeat(100)
        );
        assert!(run("MG204", &url).is_empty());
    }

    #[test]
    fn long_line_points_at_overflow() {
        let long = format!(
            "---\ndecision-makers: {}\n---\n# T\n",
            "Alice Bob ".repeat(10)
        );
        let d = run("MG204", &long);
        assert_eq!(positions(&d), vec![(2, 81)]);
    }

    #[test]
    fn counts_characters_not_bytes() {
        let text = format!("---\ntitle: {}\n---\n# T\n", "ü ".repeat(36));
        assert!(run("MG204", &text).is_empty());
    }

    #[test]
    fn configurable_maximum() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("0001-x.md"),
            "---\nstatus: accepted and more words\n---\n# T\n",
        ));
        let mut config = Config::default();
        config.metadata.max_line_length = 20;
        assert_eq!(
            run_workspace("MG204", &ws, config, &ResourceResults::disabled()).len(),
            1
        );
    }
}
