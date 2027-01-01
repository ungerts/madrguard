use super::adr_directories;
use crate::diagnostics::Severity;
use crate::formats::InputFormat;
use crate::rules::{
    Category, Check, Formats, Needs, Rule, RuleMeta, RuleOption, Sink, WorkspaceContext,
};
use crate::source::RelPath;

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG501",
        name: "invalid-filename",
        category: Category::Organization,
        default_severity: Severity::Error,
        formats: Formats::Any,
        summary: "ADR file names must follow `NNNN-brief-description.md` (or `.yaml` for YADR)",
        description: "Reports ADR files (Markdown, and YAML when YADR is enabled) in ADR directories whose names do not consist of a number with exactly `organization.number_width` digits (default 4), a hyphen, a description without whitespace, and the conventional extension of the format: `.md` for MADR, `.yaml` for YADR. Files matching `organization.ignore` (by default README.md, index.md, template files and hidden files) are not checked. Files are never renamed automatically.",
        rationale: "Fixed-width numbers keep the files sorted, and the description tells what a decision is about without opening the file.",
        valid_example: "decisions/\n├── 0001-use-postgresql.md\n└── 0002-use-rest.md",
        invalid_example: "decisions/\n├── 1-use-postgresql.md\n└── use-rest.md",
        madrlint: &["MADR44"],
        fixable: false,
        requires_network: false,
        options: &[
            RuleOption {
                key: "organization.number_width",
                description: "Number of digits (default 4).",
            },
            RuleOption {
                key: "organization.ignore",
                description: "Glob patterns of files to skip.",
            },
        ],
    },
    check: Check::Workspace(check),
    needs: Needs::Workspace(super::need_listings),
};

fn check(ctx: &WorkspaceContext<'_>, sink: &mut Sink) {
    let width = ctx.config.organization.number_width;
    sink.not_applicable(); // Unless there is an ADR file.
    for dir in adr_directories(ctx, sink) {
        for file in dir.adr_files() {
            sink.performed(); // Also if a target without a known path is skipped.
            let extension = file
                .extension()
                .and_then(InputFormat::from_extension)
                .map_or("md", |f| f.extensions()[0]);
            if let Some(problem) = problem(file, width, extension) {
                sink.report(
                    crate::rules::Finding::new(
                        file.clone(),
                        None,
                        format!(
                            "file name `{}` {problem}",
                            file.file_name().unwrap_or_default()
                        ),
                    )
                    .help(format!(
                        "rename the file to `{}-brief-description.{extension}`",
                        "N".repeat(width)
                    )),
                );
            }
        }
    }
}

fn problem(path: &RelPath, width: usize, extension: &str) -> Option<String> {
    let name = path.file_name()?;
    let Some(stem) = name
        .strip_suffix(extension)
        .and_then(|s| s.strip_suffix('.'))
    else {
        return Some(format!("must have the extension `.{extension}`"));
    };
    let digits = stem.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return Some("does not start with a number".to_owned());
    }
    if digits != width {
        return Some(format!(
            "has a {digits}-digit number; expected {width} digits"
        ));
    }
    let Some(description) = stem[digits..].strip_prefix('-') else {
        return Some("needs a hyphen after the number".to_owned());
    };
    if description.is_empty() || description.starts_with('-') {
        return Some("needs a brief description after the number".to_owned());
    }
    if description.chars().any(char::is_whitespace) {
        return Some("must not contain whitespace; use hyphens".to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{listed, paths, run};
    use crate::config::Config;

    #[test]
    fn valid_and_ignored_names() {
        let ws = listed(&[
            "0001-use-postgresql.md",
            "0002-Use-CC0-or-MIT.md",
            "README.md",
            "template.md",
            "image.png",
        ]);
        assert!(run("MG501", &ws, Config::default()).is_empty());
    }

    #[test]
    fn invalid_names() {
        let ws = listed(&[
            "1-use-postgresql.md",
            "use-rest.md",
            "0003_x.md",
            "0004-.md",
            "0005-with space.md",
            "0006-x.markdown",
        ]);
        let d = run("MG501", &ws, Config::default());
        assert_eq!(
            paths(&d),
            vec![
                "adr/0003_x.md",
                "adr/0004-.md",
                "adr/0005-with space.md",
                "adr/0006-x.markdown",
                "adr/1-use-postgresql.md",
                "adr/use-rest.md"
            ]
        );
    }

    #[test]
    fn yadr_names_when_enabled() {
        use super::super::test_support::yadr_config;
        let ws = listed(&["0001-a.yaml", "0002-b.yml", "3-c.yaml", "0004-d.md"]);
        assert_eq!(
            paths(&run("MG501", &ws, yadr_config())),
            vec!["adr/0002-b.yml", "adr/3-c.yaml"]
        );
        // Without YADR, YAML files are not ADR files.
        let ws = listed(&["0001-a.md", "notes.yaml"]);
        assert!(run("MG501", &ws, Config::default()).is_empty());
    }

    #[test]
    fn configurable_width() {
        let ws = listed(&["001-a.md", "0002-b.md"]);
        let mut config = Config::default();
        config.organization.number_width = 3;
        assert_eq!(paths(&run("MG501", &ws, config)), vec!["adr/0002-b.md"]);
    }

    #[test]
    fn excluded_from_linting_but_present_in_inventory() {
        // A Markdown file that is in the directory but not a lint target is
        // still subject to organization rules.
        let mut ws = listed(&["0001-a.md"]);
        ws.add_file(crate::rules::testing::path("adr/bad name.md"));
        assert_eq!(
            paths(&run("MG501", &ws, Config::default())),
            vec!["adr/bad name.md"]
        );
    }
}
