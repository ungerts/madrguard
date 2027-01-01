use super::adr_directories;
use crate::diagnostics::Severity;
use crate::rules::{
    Category, Check, Finding, Formats, Needs, Rule, RuleMeta, RuleOption, Sink, WorkspaceContext,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG502",
        name: "duplicate-number",
        category: Category::Organization,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "ADR numbers must be unique within a directory",
        description: "Reports ADR files whose number is already used by another ADR in the same directory. Numbers are compared numerically, so `001-a.md` and `0001-b.md` collide.",
        rationale: "Decisions are commonly referred to by number, which has to be unambiguous.",
        valid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0002-use-rest.md",
        invalid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0001-use-rest.md",
        madrlint: &["MADR43"],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "organization.ignore",
            description: "Glob patterns of files whose numbers do not count.",
        }],
    },
    check: Check::Workspace(check),
    needs: Needs::Workspace(super::need_listings),
};

fn check(ctx: &WorkspaceContext<'_>, sink: &mut Sink) {
    sink.not_applicable(); // Unless there is a numbered ADR.
    for dir in adr_directories(ctx, sink) {
        let numbered = dir.numbered();
        if !numbered.is_empty() {
            sink.performed(); // Also if a target without a known path is skipped.
        }
        for pair in numbered.windows(2) {
            let (first, second) = (&pair[0], &pair[1]);
            if first.0.number == second.0.number {
                let original = numbered
                    .iter()
                    .find(|n| n.0.number == second.0.number)
                    .map_or(first.1, |n| n.1);
                sink.report(
                    Finding::new(
                        second.1.clone(),
                        None,
                        format!(
                            "ADR number {} is already used by `{}`",
                            second.0.digits, original
                        ),
                    )
                    .help("give each ADR its own number")
                    .related(original.clone(), None, "number first used here"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{listed, paths, run};
    use crate::config::Config;

    #[test]
    fn valid() {
        assert!(
            run(
                "MG502",
                &listed(&["0001-a.md", "0002-b.md"]),
                Config::default()
            )
            .is_empty()
        );
    }

    #[test]
    fn duplicates_including_different_widths() {
        let ws = listed(&["0001-a.md", "0001-b.md", "001-c.md", "0002-d.md"]);
        let d = run("MG502", &ws, Config::default());
        assert_eq!(paths(&d), vec!["adr/0001-b.md", "adr/001-c.md"]);
        assert!(
            d.iter()
                .all(|d| d.related[0].location.path.as_str() == "adr/0001-a.md")
        );
    }

    #[test]
    fn numbers_are_shared_across_formats() {
        use super::super::test_support::yadr_config;
        let ws = listed(&["0001-a.md", "0001-b.yaml", "0002-c.yaml"]);
        assert_eq!(
            paths(&run("MG502", &ws, yadr_config())),
            vec!["adr/0001-b.yaml"]
        );
    }

    #[test]
    fn same_number_in_different_directories_is_fine() {
        let mut ws = listed(&["0001-a.md"]);
        ws.add_target(crate::source::SourceDocument::new(
            crate::rules::testing::path("other/0001-a.md"),
            "# T\n",
        ));
        assert!(run("MG502", &ws, Config::default()).is_empty());
    }
}
