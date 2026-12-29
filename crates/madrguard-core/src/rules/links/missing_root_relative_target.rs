use super::{check_paths, need_paths};
use crate::diagnostics::Severity;
use crate::resources::Requirements;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG303",
        name: "missing-root-relative-target",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "Project-root-relative links must point to existing files",
        description: "Reports links and images starting with `/` whose target does not exist. Such paths are resolved against the project root (as on GitHub), on every platform. Unlike madrlint, which treats `/x` as an absolute path on Linux and macOS but as root-relative on Windows, the result does not depend on the operating system. In YADR documents, Markdown links in string values are checked; a link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "Broken links leave readers without the referenced information, and results must not depend on the machine that runs the check.",
        valid_example: "See the [contribution guide](/CONTRIBUTING.md).",
        invalid_example: "The benchmark is in [results.csv](/home/alice/results.csv).",
        madrlint: &["MADR12c"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Document(needs),
};

fn needs(ctx: &DocumentContext<'_>, requirements: &mut Requirements) {
    need_paths(ctx, requirements, true);
}

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    check_paths(ctx, sink, true);
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::resources::ResourceResults;
    use crate::rules::testing::{path, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    #[test]
    fn root_relative_existing_and_missing() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("docs/adr/0001-x.md"),
            "[ok](/README.md) [bad](/home/alice/results.csv) [rel](missing.md)\n",
        ));
        ws.add_file(path("README.md"));
        ws.add_missing(path("home"));
        let d = run_workspace(
            "MG303",
            &ws,
            Config::default(),
            &ResourceResults::disabled(),
        );
        assert_eq!(d.len(), 1, "relative links are MG301's job");
        assert!(d[0].message.contains("home/alice/results.csv"));
        assert!(
            d[0].help
                .as_deref()
                .is_some_and(|h| h.contains("absolute file system paths"))
        );
    }

    #[test]
    fn yadr_string_values() {
        use crate::config::Config;
        let mut config: Config = crate::rules::testing::yadr_config();
        config.lint.select = vec!["MG303".into()];
        let mut ws = crate::workspace::Workspace::new();
        ws.add_target(crate::source::SourceDocument::new(
            crate::rules::testing::path("docs/adr/0001-x.yaml"),
            "more-information: '[a](/docs/missing.md) [b](/README.md)'\n",
        ));
        ws.add_file(crate::rules::testing::path("README.md"));
        ws.mark_listed(crate::rules::testing::path("docs"));
        let d = crate::rules::testing::run_workspace(
            "MG303",
            &ws,
            config,
            &crate::resources::ResourceResults::disabled(),
        );
        assert_eq!(crate::rules::testing::positions(&d), vec![(1, 20)]);
    }
}
