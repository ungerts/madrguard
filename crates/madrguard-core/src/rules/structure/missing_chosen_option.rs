use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG106",
        name: "missing-chosen-option",
        category: Category::Structure,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "The decision outcome must name the chosen option",
        description: "Reports a decision outcome that does not name the chosen option. In MADR, a paragraph or list item of `Decision Outcome` must contain `Chosen option:` (also accepted: `Chosen alternative:`, `Selected option:`, `Selected alternative:`, and the MADR 4.x development wording `We chose option`), matched case-insensitively at word boundaries and ignoring inline formatting. The statement must name an option: `Chosen option:` with nothing after it does not count. An outcome written only as subsections (for example `### Option 2`) is reported too, because the statement must be in the section's own text. An empty outcome section (no subsections, and no content other than HTML comments) is left to MG105: it is not reported here, even if MG105 is not active. The same applies to a section with only empty `Consequences` or `Confirmation` subsections, which MG105 reports instead. In YADR, `decision-outcome.chosen-option.link` must be present and not empty; because MG105 does not apply to YADR, an empty `decision-outcome: {}` is reported here.",
        rationale: "Readers look for the decision first; an outcome without a clearly named choice is ambiguous.",
        valid_example: "## Decision Outcome\n\nChosen option: \"PostgreSQL\", because the team knows it well.",
        invalid_example: "## Decision Outcome\n\nWe go with PostgreSQL.",
        madrlint: &["MADR03a"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let Some(outcome) = &ctx.adr().outcome else {
        return;
    };
    let has_content = !outcome.text.trim().is_empty()
        || !outcome.consequences.is_empty()
        || outcome
            .confirmation
            .as_ref()
            .is_some_and(|c| !c.value.trim().is_empty());
    // MADR leaves empty outcome sections to MG105; YADR has no such rule,
    // and `chosen-option` is required there.
    if outcome.chosen.is_none() && (has_content || ctx.markdown().is_none()) {
        sink.report(
            ctx.finding(
                Span::empty(outcome.span.start),
                "the decision outcome does not name the chosen option",
            )
            .help(ctx.for_format(
                "start the section with `Chosen option: \"<option>\", because <justification>`",
                "add `chosen-option` with a `link` to the option, such as `link: *postgresql`",
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::Linter;
    use crate::rules::testing::{
        VALID_MADR, VALID_YADR, path, positions, run, run_yadr, yadr_config,
    };
    use crate::source::SourceDocument;

    /// Rule ID and line of each finding with the given `lint.select` and
    /// `lint.ignore`.
    fn findings(file: &str, text: &str, select: &[&str], ignore: &[&str]) -> Vec<(String, usize)> {
        let mut config = yadr_config();
        config.lint.select = select.iter().map(|&s| s.to_owned()).collect();
        config.lint.ignore = ignore.iter().map(|&s| s.to_owned()).collect();
        let linter = Linter::new(config).expect("config");
        let report = linter.check_document(SourceDocument::new(path(file), text));
        let mut found: Vec<_> = report
            .diagnostics
            .iter()
            .map(|d| (d.rule_id.clone(), positions(std::slice::from_ref(d))[0].0))
            .collect();
        found.sort_unstable();
        found
    }

    /// Checks the findings with MG105 and MG106, only MG105 and only MG106.
    fn assert_division(file: &str, text: &str, mg105: &[usize], mg106: &[usize]) {
        let of = |id: &str, lines: &[usize]| {
            lines
                .iter()
                .map(|&l| (id.to_owned(), l))
                .collect::<Vec<_>>()
        };
        let (only_105, only_106) = (of("MG105", mg105), of("MG106", mg106));
        let both = [only_105.clone(), only_106.clone()].concat();
        assert!(!both.is_empty(), "no rule reports {text:?}");
        let found = |select: &[&str], ignore: &[&str]| findings(file, text, select, ignore);
        assert_eq!(found(&["MG105", "MG106"], &[]), both, "{text:?}");
        assert_eq!(found(&["MG105"], &[]), only_105, "{text:?}");
        assert_eq!(found(&["MG106"], &[]), only_106, "{text:?}");
        // Ignoring a rule is the same as not selecting it.
        assert_eq!(found(&["MG105", "MG106"], &["MG105"]), only_106, "{text:?}");
        assert_eq!(found(&["MG105", "MG106"], &["MG106"]), only_105, "{text:?}");
    }

    #[test]
    fn madr_outcome_is_shared_with_empty_section() {
        // Content of the section, lines reported by MG105 and by MG106.
        let cases: &[(&str, &[usize], &[usize])] = &[
            // Empty: only MG105 reports, so MG106 alone finds nothing.
            ("", &[3], &[]),
            ("\n   \n\n## More Information\n\nx\n", &[3], &[]),
            ("\n<!-- todo -->\n", &[3], &[]),
            ("\n<!-- a -->\n\n<!-- b\nc -->\n", &[3], &[]),
            ("\n[a]: https://a.example\n", &[3], &[]),
            // Only empty subsections: MG105 reports those.
            ("\n### Consequences\n", &[5], &[]),
            (
                "\n### Consequences\n\n<!-- c -->\n\n### Confirmation\n",
                &[5, 9],
                &[],
            ),
            // Not empty, but without a statement: MG106 reports.
            ("\nWe go with X.\n", &[], &[3]),
            ("\nX <!-- todo -->\n", &[], &[3]),
            ("\nChosen option:\n", &[], &[3]),
            ("\n### Consequences\n\n* Good, because fast\n", &[], &[3]),
            ("\n### Confirmation\n\nA review.\n", &[], &[3]),
            // The heading of another subsection counts as text of the outcome.
            ("\n### Option 2\n", &[5], &[3]),
        ];
        for (content, mg105, mg106) in cases {
            let text = format!("# T\n\n## Decision Outcome\n{content}");
            assert_division("docs/adr/0001-test.md", &text, mg105, mg106);
        }
    }

    #[test]
    fn yadr_outcome_is_not_shared() {
        for outcome in [
            " {}\n",
            "\n  chosen-option:\n",
            "\n  chosen-option: {}\n",
            "\n  chosen-option:\n    link: ''\n",
            "\n  consequences:\n    positive: [fast]\n",
        ] {
            let text = format!("title: T\ndecision-outcome:{outcome}");
            let line = if outcome.starts_with('\n') { 3 } else { 2 };
            assert_division("docs/adr/0001-test.yaml", &text, &[], &[line]);
        }
    }

    #[test]
    fn yadr_outcome_without_chosen_option() {
        assert!(run_yadr("MG106", VALID_YADR).is_empty());
        // Even an empty outcome mapping: YADR has no empty-section rule.
        let d = run_yadr("MG106", "title: T\ndecision-outcome: {}\n");
        assert_eq!(positions(&d), vec![(2, 19)]);
        assert!(d[0].help.as_deref().is_some_and(|h| h.contains("link: *")));
        let d = run_yadr(
            "MG106",
            "decision-outcome:\n  chosen-option:\n    justification: x\n",
        );
        assert_eq!(d.len(), 1);
        // No outcome at all is left to MG104.
        assert!(run_yadr("MG106", "title: T\n").is_empty());
    }

    #[test]
    fn valid_variants() {
        assert!(run("MG106", VALID_MADR).is_empty());
        for statement in [
            "**Chosen option:** \"X\", because y.",
            "Selected option: X, because y.",
            "Chosen alternative: X, because y.",
            "We chose option \"X\", because y.",
            "* Chosen option: \"X\", because y.",
        ] {
            let text = format!("# T\n\n## Decision Outcome\n\n{statement}\n");
            assert!(run("MG106", &text).is_empty(), "{statement}");
        }
    }

    #[test]
    fn missing_statement() {
        let d = run(
            "MG106",
            "# T\n\n## Decision Outcome\n\nWe go with PostgreSQL.\n",
        );
        assert_eq!(positions(&d), vec![(3, 1)]);
    }

    #[test]
    fn prefix_inside_word_does_not_count() {
        assert_eq!(
            run(
                "MG106",
                "# T\n\n## Decision Outcome\n\nUnchosen option: X\n"
            )
            .len(),
            1
        );
    }

    #[test]
    fn empty_outcome_is_left_to_empty_section() {
        assert!(run("MG106", "# T\n\n## Decision Outcome\n\n<!-- todo -->\n").is_empty());
    }

    #[test]
    fn empty_statement_does_not_name_an_option() {
        for statement in [
            "Chosen option:\n\nWe will see.",
            "Chosen option: \"\"",
            "Chosen option:\n\n* **X**\n\nBecause it is small.",
        ] {
            let text = format!("# T\n\n## Decision Outcome\n\n{statement}\n");
            assert_eq!(positions(&run("MG106", &text)), vec![(3, 1)], "{statement}");
        }
    }

    #[test]
    fn outcome_with_only_subsections_is_reported() {
        let text = "# T\n\n## Decision Outcome\n\n### X\n\nWe take X because it is fast.\n";
        assert_eq!(positions(&run("MG106", text)), vec![(3, 1)]);
    }

    #[test]
    fn outcome_with_only_consequences_is_reported() {
        let text = "# T\n\n## Decision Outcome\n\n### Consequences\n\n* Good, because fast\n";
        assert_eq!(run("MG106", text).len(), 1);
    }

    #[test]
    fn statement_in_subsection_does_not_count() {
        let text =
            "# T\n\n## Decision Outcome\n\nSee below.\n\n### Consequences\n\n* Chosen option: X\n";
        assert_eq!(run("MG106", text).len(), 1);
    }
}
