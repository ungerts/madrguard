use super::{classified, noun};
use crate::diagnostics::Severity;
use crate::links::LinkTarget;
use crate::rules::{ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, Sink};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG304",
        name: "nonportable-path",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "Links must not use machine-specific file system paths",
        description: "Reports links and images that use drive letters (`C:\\...`), UNC paths (`\\\\server\\share`), `file:` URLs, home-directory paths (`~/...`) or backslashes as path separators. These work on one machine or operating system only. Paths starting with `/` are project-root-relative and checked by MG303. In YADR documents, Markdown links in string values are checked; a link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "Absolute and platform-specific paths break for every other reader of the ADR.",
        valid_example: "The benchmark is in [results.csv](results.csv).",
        invalid_example: "The benchmark is in [results.csv](C:\\Users\\alice\\results.csv).",
        madrlint: &["MADR12d"],
        fixable: false,
        requires_network: false,
        options: &[],
    },
    check: Check::Document(check),
    needs: Needs::Nothing,
};

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    for (link, target) in classified(ctx) {
        if let LinkTarget::NonPortable(kind) = target {
            sink.report(
                ctx.finding(
                    link.span,
                    format!(
                        "{} target `{}` is {}",
                        noun(link),
                        link.destination,
                        kind.describe()
                    ),
                )
                .help("use a path relative to the ADR with `/` as separator"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rules::testing::{positions, run};

    #[test]
    fn valid() {
        assert!(
            run(
                "MG304",
                "[a](x.md) [b](/README.md) [c](https://example.org)\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn non_portable_variants() {
        let text = "[a](C:\\x.csv)\n[b](<\\\\srv\\share\\x>)\n[c](file:///etc/hosts)\n[d](~/notes.md)\n![e](<images\\a.png>)\n";
        assert_eq!(
            positions(&run("MG304", text)),
            vec![(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]
        );
    }

    #[test]
    fn yadr_string_values() {
        use crate::rules::testing::{positions, run_yadr};
        let d = run_yadr("MG304", "more-information: \"[a](file:///etc/x)\"\n");
        assert_eq!(positions(&d), vec![(1, 20)]);
    }
}
