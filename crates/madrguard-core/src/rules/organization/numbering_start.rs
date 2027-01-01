use super::listed_adr_directories;
use crate::diagnostics::Severity;
use crate::rules::{
    Category, Check, Finding, Formats, Needs, Rule, RuleMeta, RuleOption, Sink, WorkspaceContext,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG503",
        name: "numbering-start",
        category: Category::Organization,
        default_severity: Severity::Warning,
        formats: Formats::Any,
        summary: "ADR numbering must start at an allowed number",
        description: "Reports an ADR directory whose smallest ADR number is not one of `organization.start_numbers` (default 0 and 1). A directory whose complete listing is unknown, such as that of a single checked file, is reported as a skipped check.",
        rationale: "A sequence that starts late raises the question whether decisions got lost.",
        valid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0002-use-rest.md",
        invalid_example: "decisions/\n├── 0002-use-postgresql.md\n└── 0003-use-rest.md",
        madrlint: &["MADR41a"],
        fixable: false,
        requires_network: false,
        options: &[
            RuleOption {
                key: "organization.start_numbers",
                description: "Allowed numbers of the first ADR (default [0, 1]).",
            },
            RuleOption {
                key: "organization.ignore",
                description: "Glob patterns of files whose numbers do not count.",
            },
        ],
    },
    check: Check::Workspace(check),
    needs: Needs::Workspace(super::need_listings),
};

fn check(ctx: &WorkspaceContext<'_>, sink: &mut Sink) {
    let allowed = &ctx.config.organization.start_numbers;
    sink.not_applicable(); // Unless there is a numbered ADR.
    for dir in listed_adr_directories(ctx, sink) {
        let numbered = dir.numbered();
        let Some((first, path)) = numbered.first() else {
            continue;
        };
        sink.performed(); // Also if other directories are skipped.
        if !allowed.contains(&first.number) {
            let list = allowed
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(" or ");
            sink.report(
                Finding::new(
                    (*path).clone(),
                    None,
                    format!(
                        "ADR numbering in `{}` starts at {}; expected {list}",
                        dir.path, first.number
                    ),
                )
                .help("renumber the ADRs or configure `organization.start_numbers`"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_skips_only_unknown_listings, listed, paths, run};
    use crate::config::Config;

    #[test]
    fn valid_starts() {
        assert!(
            run(
                "MG503",
                &listed(&["0000-a.md", "0001-b.md"]),
                Config::default()
            )
            .is_empty()
        );
        assert!(run("MG503", &listed(&["0001-b.md"]), Config::default()).is_empty());
        assert!(run("MG503", &listed(&["README.md"]), Config::default()).is_empty());
    }

    #[test]
    fn late_start() {
        let d = run(
            "MG503",
            &listed(&["0002-a.md", "0004-b.md"]),
            Config::default(),
        );
        assert_eq!(paths(&d), vec!["adr/0002-a.md"]);
    }

    #[test]
    fn configurable_start() {
        let mut config = Config::default();
        config.organization.start_numbers = vec![100];
        assert!(run("MG503", &listed(&["0100-a.md"]), config).is_empty());
    }

    #[test]
    fn only_unknown_listings_are_skipped() {
        assert_skips_only_unknown_listings("MG503");
    }
}
