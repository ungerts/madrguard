use super::listed_adr_directories;
use crate::diagnostics::Severity;
use crate::rules::{
    Category, Check, Finding, Formats, Needs, Rule, RuleMeta, RuleOption, Sink, WorkspaceContext,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG505",
        name: "unexpected-file",
        category: Category::Organization,
        default_severity: Severity::Warning,
        formats: Formats::Any,
        summary: "ADR directories must contain only ADRs",
        description: "Reports files in an ADR directory that are not ADR files (Markdown, or YAML when YADR is enabled in `files.formats`) and do not match `organization.ignore`. Subdirectories (for example `images/`) are not checked. A directory whose complete listing is unknown, such as that of a single checked file, is reported as a skipped check. This replaces madrlint's `.madrlintignore` file with a configuration setting.",
        rationale: "The directory listing serves as an overview of all decisions.",
        valid_example: "decisions/\n├── 0001-use-postgresql.md\n└── images/\n    └── overview.png",
        invalid_example: "decisions/\n├── 0001-use-postgresql.md\n└── overview.png",
        madrlint: &["MADR42"],
        fixable: false,
        requires_network: false,
        options: &[RuleOption {
            key: "organization.ignore",
            description: "Glob patterns of files allowed in ADR directories.",
        }],
    },
    check: Check::Workspace(check),
    needs: Needs::Workspace(super::need_listings),
};

fn check(ctx: &WorkspaceContext<'_>, sink: &mut Sink) {
    sink.not_applicable(); // Unless there is a file that is not ignored.
    for dir in listed_adr_directories(ctx, sink) {
        if !dir.files.is_empty() {
            sink.performed(); // Also if other directories are skipped.
        }
        for file in dir.files.iter().filter(|f| !dir.is_adr_file(f)) {
            sink.report(
                Finding::new(
                    file.clone(),
                    None,
                    format!(
                        "unexpected file `{}` in ADR directory `{}`",
                        file.file_name().unwrap_or_default(),
                        dir.path
                    ),
                )
                .help("move it into a subdirectory, or add it to `organization.ignore`"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{assert_skips_only_unknown_listings, listed, paths, run};
    use crate::config::Config;

    #[test]
    fn valid() {
        let ws = listed(&["0001-a.md", "images/overview.png", ".gitkeep", "README.md"]);
        assert!(run("MG505", &ws, Config::default()).is_empty());
    }

    #[test]
    fn foreign_files() {
        let ws = listed(&["0001-a.md", "overview.png", "notes.txt", "0002-b.yaml"]);
        assert_eq!(
            paths(&run("MG505", &ws, Config::default())),
            vec!["adr/0002-b.yaml", "adr/notes.txt", "adr/overview.png"]
        );
    }

    #[test]
    fn yadr_files_are_expected_when_enabled() {
        use super::super::test_support::yadr_config;
        let ws = listed(&["0001-a.md", "0002-b.yaml", "notes.txt"]);
        assert_eq!(
            paths(&run("MG505", &ws, yadr_config())),
            vec!["adr/notes.txt"]
        );
        // A directory with only YADR files is an ADR directory too.
        let ws = listed(&["0001-a.yaml", "notes.txt"]);
        assert_eq!(
            paths(&run("MG505", &ws, yadr_config())),
            vec!["adr/notes.txt"]
        );
        assert!(run("MG505", &ws, Config::default()).is_empty());
    }

    #[test]
    fn ignore_patterns() {
        let ws = listed(&["0001-a.md", "overview.png", "notes.txt"]);
        let mut config = Config::default();
        config.organization.ignore = vec!["*.png".into()];
        assert_eq!(paths(&run("MG505", &ws, config)), vec!["adr/notes.txt"]);
    }

    #[test]
    fn only_unknown_listings_are_skipped() {
        assert_skips_only_unknown_listings("MG505");
    }
}
