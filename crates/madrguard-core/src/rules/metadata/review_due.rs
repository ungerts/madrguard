use super::{MetadataBlock, metadata_block, skip_unreadable};
use crate::date::CalendarDate;
use crate::diagnostics::Severity;
use crate::rules::{Category, Check, DocumentContext, Formats, Needs, Rule, RuleMeta, Sink};
use crate::source::Span;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG207",
        name: "review-due",
        category: Category::Metadata,
        default_severity: Severity::Info,
        formats: Formats::Any,
        summary: "Decisions should be reviewed when their review date is reached",
        description: "Reports decisions whose `review-date` (`YYYY-MM-DD`, in the front matter or in the YADR `metadata`) is today or in the past, unless `last-reviewed` records a review on or after that date. To complete a review, set `last-reviewed` to the day of the review; to schedule another one, also move `review-date`. Both keys are optional madrguard extensions of the MADR and YADR metadata; decisions without `review-date` are never reported. Decisions whose status starts with `rejected`, `deprecated` or `superseded` need no review and are ignored. The current date is supplied by the caller: the command line uses the current UTC date or `--today`. If it is unknown, if the metadata cannot be read, or if one of the two values is not a date, the check is skipped.",
        rationale: "Decisions rest on assumptions that change. A review date only helps if somebody is reminded of it.",
        valid_example: "---\nstatus: accepted\nreview-date: 2024-05-01\nlast-reviewed: 2024-05-03\n---",
        invalid_example: "---\nstatus: accepted\nreview-date: 2024-05-01\n---",
        madrlint: &[],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

/// First words of a status that ends the life of a decision.
const CLOSED: &[&str] = &["rejected", "deprecated", "superseded"];

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    let metadata = &ctx.adr().metadata;
    let Some(review) = &metadata.review_date else {
        // Unreadable metadata can contain a review date.
        return match metadata_block(ctx) {
            MetadataBlock::Unreadable => skip_unreadable(ctx.path(), sink),
            MetadataBlock::Known(..) => sink.not_applicable(),
        };
    };
    if metadata
        .status
        .as_ref()
        .is_some_and(|s| is_closed(&s.value))
    {
        return sink.not_applicable();
    }
    let mut skip = |span: Span, reason: String| sink.skip(ctx.path().clone(), Some(span), reason);
    let date = match review.value.parse::<CalendarDate>() {
        Ok(date) => date,
        Err(e) => return skip(review.span, format!("cannot read `review-date`: {e}")),
    };
    if let Some(last) = &metadata.last_reviewed {
        match last.value.parse::<CalendarDate>() {
            Ok(last) if last >= date => return,
            Ok(_) => {}
            Err(e) => return skip(last.span, format!("cannot read `last-reviewed`: {e}")),
        }
    }
    let Some(today) = ctx.workspace.today() else {
        return skip(review.span, "the current date is unknown".to_owned());
    };
    if date <= today {
        sink.report(
            ctx.finding(
                review.span,
                format!("this decision is due for review since {date}"),
            )
            .help("review the decision, then set `last-reviewed` to the day of the review; move `review-date` to schedule another one"),
        );
    }
}

fn is_closed(status: &str) -> bool {
    let word = status
        .split(|c: char| !c.is_alphabetic())
        .find(|w| !w.is_empty())
        .unwrap_or_default();
    CLOSED.iter().any(|c| c.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests {
    use crate::diagnostics::Report;
    use crate::engine::Linter;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{VALID_YADR, path, positions, yadr_config};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    fn run_on(today: Option<&str>, file: &str, text: &str) -> Report {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path(file), text));
        if let Some(today) = today {
            ws.set_today(today.parse().expect("date"));
        }
        let mut config = yadr_config();
        config.lint.select = vec!["MG207".to_owned()];
        Linter::new(config)
            .expect("config")
            .check_workspace(&ws, &ResourceResults::disabled())
    }

    fn madr(today: Option<&str>, front_matter: &str) -> Report {
        let text = format!("---\n{front_matter}\n---\n\n# T\n");
        run_on(today, "docs/adr/0001-test.md", &text)
    }

    #[test]
    fn due_on_and_after_the_review_date() {
        let text = "status: accepted\nreview-date: 2025-06-01";
        assert!(madr(Some("2025-05-31"), text).diagnostics.is_empty());
        for today in ["2025-06-01", "2026-01-01"] {
            let report = madr(Some(today), text);
            assert_eq!(positions(&report.diagnostics), vec![(3, 14)]);
            assert_eq!(
                report.diagnostics[0].message,
                "this decision is due for review since 2025-06-01"
            );
        }
    }

    #[test]
    fn quoted_dates_crlf_and_missing_status() {
        let report = madr(
            Some("2026-01-01"),
            "x: \u{e4}\r\nreview-date: '2025-06-01'\r",
        );
        assert_eq!(positions(&report.diagnostics), vec![(3, 14)]);
    }

    #[test]
    fn a_review_on_or_after_the_review_date_completes_it() {
        let with = |last: &str| {
            let text = format!("review-date: 2025-06-01\nlast-reviewed: {last}");
            madr(Some("2026-01-01"), &text)
        };
        for last in ["2025-06-01", "2025-07-15"] {
            let report = with(last);
            assert!(report.diagnostics.is_empty() && report.skipped.is_empty());
        }
        // An earlier review does not complete the scheduled one.
        assert_eq!(with("2025-05-31").diagnostics.len(), 1);
        assert_eq!(with("").diagnostics.len(), 1);
        let report = with("done");
        assert!(report.diagnostics.is_empty());
        assert!(report.skipped[0].reason.contains("`last-reviewed`"));
    }

    #[test]
    fn closed_decisions_are_ignored() {
        for status in ["rejected", "Deprecated", "superseded by ADR-0005"] {
            let text = format!("status: {status}\nreview-date: 2025-06-01");
            let report = madr(Some("2026-01-01"), &text);
            assert!(report.diagnostics.is_empty() && report.skipped.is_empty());
        }
        let text = "status: proposed\nreview-date: 2025-06-01";
        assert_eq!(madr(Some("2026-01-01"), text).diagnostics.len(), 1);
    }

    #[test]
    fn nothing_to_check_without_a_review_date() {
        for text in ["status: accepted", "review-date:", "review-date: ~"] {
            let report = madr(None, text);
            assert!(
                report.diagnostics.is_empty() && report.skipped.is_empty(),
                "{text}"
            );
        }
    }

    #[test]
    fn unreadable_metadata_is_skipped() {
        let date = "review-date: 2025-06-01";
        for (file, text) in [
            ("0001-test.md", format!("---\n{date}\n\n# T\n")),
            (
                "0001-test.md",
                format!("---\nstatus: [x\n{date}\n---\n\n# T\n"),
            ),
            ("0001-test.yaml", "title: T\nmetadata: text\n".to_owned()),
        ] {
            let report = run_on(Some("2026-01-01"), &format!("docs/adr/{file}"), &text);
            assert!(report.diagnostics.is_empty(), "{text}");
            assert_eq!(report.skipped.len(), 1, "{text}");
            let reason = &report.skipped[0].reason;
            assert_eq!(reason, "the metadata could not be read", "{text}");
        }
    }

    #[test]
    fn unknown_facts_are_skipped() {
        let report = madr(None, "review-date: 2025-06-01");
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.skipped[0].reason, "the current date is unknown");
        let report = madr(Some("2026-01-01"), "review-date: next year");
        assert!(report.diagnostics.is_empty());
        assert!(
            report.skipped[0]
                .reason
                .contains("`next year` is not a date")
        );
    }

    #[test]
    fn yadr() {
        let text = VALID_YADR.replace(
            "  status: accepted\n",
            "  status: accepted\n  review-date: \"2025-06-01\"\n",
        );
        let report = run_on(Some("2026-01-01"), "docs/adr/0001-test.yaml", &text);
        assert_eq!(positions(&report.diagnostics), vec![(4, 16)]);
    }
}
