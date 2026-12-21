use super::{check_paths, need_paths};
use crate::diagnostics::Severity;
use crate::resources::Requirements;
use crate::rules::{Category, Check, DocumentContext, MADR_ONLY, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG303",
        name: "missing-root-relative-target",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: MADR_ONLY,
        summary: "Project-root-relative links must point to existing files",
        description: "Reports links and images starting with `/` whose target does not exist. Such paths are resolved against the project root (as on GitHub), on every platform. Unlike madrlint, which treats `/x` as an absolute path on Linux and macOS but as root-relative on Windows, the result does not depend on the operating system.",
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
}
