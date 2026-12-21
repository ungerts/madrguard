use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG601",
        name: "unknown-chosen-option",
        category: Category::Semantic,
        default_severity: Severity::Warning,
        formats: Formats::Any,
        summary: "The chosen option must be one of the considered options",
        description: "Reports a chosen option that matches none of the considered options. Titles are compared case-insensitively, ignoring quotes, punctuation and extra whitespace; a considered option also matches if it starts with the chosen title followed by a separator (for example `PostgreSQL – relational database` matches `PostgreSQL`). Skipped when either element is missing or has no options.",
        rationale: "Choosing an option that was never considered suggests a renamed or forgotten option and confuses readers.",
        valid_example: "## Considered Options\n\n* PostgreSQL\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "## Considered Options\n\n* PostgreSQL\n* MongoDB\n\n## Decision Outcome\n\nChosen option: \"MySQL\", because the team knows it well.",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let adr = ctx.adr();
    let (Some(options), Some(chosen)) = (
        adr.considered_options.as_ref(),
        adr.outcome.as_ref().and_then(|o| o.chosen.as_ref()),
    ) else {
        return;
    };
    let wanted = normalize(&chosen.title.value);
    if options.options.is_empty() || wanted.is_empty() {
        return;
    }
    if options
        .options
        .iter()
        .any(|o| matches(&normalize(&o.title.value), &wanted))
    {
        return;
    }
    let names = options
        .options
        .iter()
        .map(|o| format!("`{}`", o.title.value))
        .collect::<Vec<_>>()
        .join(", ");
    sink.report(
        ctx.finding(
            chosen.statement.span,
            format!(
                "chosen option `{}` is not among the considered options",
                chosen.title.value
            ),
        )
        .help(format!(
            "use the title of one of the considered options: {names}"
        ))
        .related(ctx.path().clone(), Some(options.span), "considered options"),
    );
}

pub(super) fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn matches(option: &str, chosen: &str) -> bool {
    option == chosen
        || option
            .strip_prefix(chosen)
            .is_some_and(|rest| rest.starts_with(' '))
        || chosen
            .strip_prefix(option)
            .is_some_and(|rest| rest.starts_with(' '))
}

#[cfg(test)]
mod tests {
    #[test]
    fn yadr_links() {
        use crate::rules::testing::{VALID_YADR, run_yadr};
        assert!(run_yadr("MG601", VALID_YADR).is_empty());
        // An alias to something other than an option.
        let text = "considered-options:\n  - &a Option A\nmore-information: &other Something else\ndecision-outcome:\n  chosen-option:\n    link: *other\n    justification: x\n";
        let d = run_yadr("MG601", text);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("`Something else`"));
        // An option ID as a string, as in the YADR bare template.
        let text = "considered-options:\n  - &a Option A\ndecision-outcome:\n  chosen-option:\n    link: \"*a\"\n    justification: x\n";
        assert!(run_yadr("MG601", text).is_empty());
    }

    use crate::rules::testing::{VALID_MADR, run};

    fn doc(options: &str, chosen: &str) -> String {
        format!(
            "# T\n\n## Considered Options\n\n{options}\n\n## Decision Outcome\n\nChosen option: {chosen}, because y.\n"
        )
    }

    #[test]
    fn valid_matches() {
        assert!(run("MG601", VALID_MADR).is_empty());
        assert!(
            run(
                "MG601",
                &doc("* \"PostgreSQL\"\n* MongoDB", "\"postgresql\"")
            )
            .is_empty()
        );
        assert!(
            run(
                "MG601",
                &doc(
                    "* [MADR](https://adr.github.io/madr/) 2.1.2 – The Markdown ADR",
                    "\"MADR 2.1.2\""
                )
            )
            .is_empty()
        );
        assert!(run("MG601", &doc("* Use *Rust*", "\"Use Rust\"")).is_empty());
        // Option titles containing quotes, chosen in doubled quotes.
        assert!(
            run(
                "MG601",
                &doc(
                    "* \"A\" and \"B\"\n* \"C\" and \"D\"",
                    "\"\"A\" and \"B\"\""
                )
            )
            .is_empty()
        );
    }

    #[test]
    fn unknown_option() {
        let d = run("MG601", &doc("* PostgreSQL\n* MongoDB", "\"MySQL\""));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].related.len(), 1);
    }

    #[test]
    fn prefix_must_end_at_word_boundary() {
        assert_eq!(run("MG601", &doc("* PostgreSQL", "\"Postgres\"")).len(), 1);
    }

    #[test]
    fn skipped_without_options() {
        assert!(
            run(
                "MG601",
                "# T\n\n## Decision Outcome\n\nChosen option: X, because y.\n"
            )
            .is_empty()
        );
    }
}
