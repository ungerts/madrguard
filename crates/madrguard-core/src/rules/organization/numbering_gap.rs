use super::adr_directories;
use crate::diagnostics::Severity;
use crate::rules::{
    Category, Check, Finding, Formats, Needs, Rule, RuleMeta, RuleOption, Sink, WorkspaceContext,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG504",
        name: "numbering-gap",
        category: Category::Organization,
        default_severity: Severity::Warning,
        formats: Formats::Any,
        summary: "ADR numbers must not have gaps",
        description: "Reports each gap in the numbering of an ADR directory, at the first file after the gap. Disabled when `organization.require_contiguous_numbers` is false. Only directories whose complete listing is known are checked.",
        rationale: "A gap raises the question whether a decision got lost.",
        valid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0002-use-rest.md",
        invalid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0004-use-rest.md",
        madrlint: &["MADR41b"],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "organization.require_contiguous_numbers",
            description: "Report gaps (default true).",
        }],
    },
    check: Check::Workspace(check),
    needs: Needs::Workspace(super::need_listings),
};

fn check(ctx: &WorkspaceContext<'_>, sink: &mut Sink) {
    if !ctx.config.organization.require_contiguous_numbers {
        return;
    }
    let width = ctx.config.organization.number_width;
    for dir in adr_directories(ctx).into_iter().filter(|d| d.complete) {
        let numbered = dir.numbered();
        for pair in numbered.windows(2) {
            let (previous, next) = (pair[0].0.number, pair[1].0.number);
            if next > previous + 1 {
                let missing = if next == previous + 2 {
                    format!("{:0width$} is", previous + 1)
                } else {
                    format!("{:0width$} to {:0width$} are", previous + 1, next - 1)
                };
                sink.report(
                    Finding::new(
                        pair[1].1.clone(),
                        None,
                        format!("ADR number {missing} missing before `{}`", pair[1].1),
                    )
                    .help("renumber the ADRs, or keep a placeholder ADR for withdrawn numbers"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{listed, run};
    use crate::config::Config;

    #[test]
    fn contiguous_and_duplicates_are_fine() {
        assert!(
            run(
                "MG504",
                &listed(&["0001-a.md", "0002-b.md", "0002-c.md", "0003-d.md"]),
                Config::default()
            )
            .is_empty()
        );
    }

    #[test]
    fn gaps() {
        let d = run(
            "MG504",
            &listed(&["0001-a.md", "0003-b.md", "0007-c.md"]),
            Config::default(),
        );
        let messages: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(
            messages,
            vec![
                "ADR number 0002 is missing before `adr/0003-b.md`",
                "ADR number 0004 to 0006 are missing before `adr/0007-c.md`",
            ]
        );
    }

    #[test]
    fn can_be_disabled() {
        let mut config = Config::default();
        config.organization.require_contiguous_numbers = false;
        assert!(run("MG504", &listed(&["0001-a.md", "0005-b.md"]), config).is_empty());
    }
}
