use super::classified;
use crate::diagnostics::Severity;
use crate::links::LinkTarget;
use crate::resources::{Requirements, ResourceOutcome};
use crate::rules::{
    ALL_FORMATS, Category, Check, DocumentContext, Needs, Rule, RuleMeta, RuleOption, Sink,
};

pub(crate) const RULE: Rule = Rule {
    meta: RuleMeta {
        id: "MG305",
        name: "broken-external-link",
        category: Category::Links,
        default_severity: Severity::Error,
        formats: ALL_FORMATS,
        summary: "External links must be reachable (opt-in network check)",
        description: "Reports `http`/`https` links that a network check confirmed as broken, for example HTTP 404 or 410. Network access is opt-in (`--check-links` or `links.network = true`) and is performed by the caller, not by the rule. Unreachable hosts, timeouts, rate limiting and access denial do not prove a link broken; they are reported as skipped checks. URLs are deduplicated (fragments removed) before checking. In YADR documents, Markdown links in string values are checked; a link whose position in the YAML source cannot be determined is reported at its value.",
        rationale: "Broken links make it impossible to follow up on the sources of a decision.",
        valid_example: "See the [PostgreSQL documentation](https://www.postgresql.org/docs/).",
        invalid_example: "See the [PostgreSQL documentation](https://www.postgresql.org/no-such-page).",
        madrlint: &["MADR11"],
        fixable: false,
        requires_network: true,
        options: &[
            RuleOption {
                key: "links.network",
                description: "Enable network validation (default false).",
            },
            RuleOption {
                key: "links.exclude",
                description: "URL prefixes that are never checked.",
            },
        ],
    },
    check: Check::Document(check),
    needs: Needs::Document(needs),
};

/// The URL as requested: without fragment, which is never sent to a server.
pub(crate) fn request_url(url: &str) -> &str {
    url.split_once('#').map_or(url, |(u, _)| u)
}

fn excluded(ctx: &DocumentContext<'_>, url: &str) -> bool {
    ctx.config
        .links
        .exclude
        .iter()
        .any(|prefix| url.starts_with(prefix.as_str()))
}

fn needs(ctx: &DocumentContext<'_>, requirements: &mut Requirements) {
    for (_, target) in classified(ctx) {
        if let LinkTarget::External(url) = target
            && !excluded(ctx, &url)
        {
            requirements.urls.insert(request_url(&url).to_owned());
        }
    }
}

fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
    // Also while link checks are off: enabling them would not help.
    if !ctx.parsed.complete {
        return sink.skip_incomplete(ctx.path());
    }
    sink.not_applicable(); // Unless there is an external link to check.
    for (link, target) in classified(ctx) {
        let LinkTarget::External(url) = target else {
            continue;
        };
        if excluded(ctx, &url) {
            continue;
        }
        if !ctx.resources.is_enabled() {
            sink.unvalidated();
            return;
        }
        match ctx.resources.get(request_url(&url)) {
            Some(ResourceOutcome::Valid) => sink.performed(),
            Some(outcome @ ResourceOutcome::Invalid { .. }) => sink.report(
                ctx.finding(
                    link.span,
                    format!("external link `{url}` is broken: {outcome}"),
                )
                .help("correct or remove the link"),
            ),
            Some(outcome) => sink.skip(
                ctx.path().clone(),
                Some(link.span),
                format!("`{url}` could not be verified: {outcome}"),
            ),
            None => sink.skip(
                ctx.path().clone(),
                Some(link.span),
                format!("`{url}` was not checked"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::engine::Linter;
    use crate::resources::{ResourceOutcome, ResourceResults};
    use crate::rules::testing::{path, run_workspace};
    use crate::source::SourceDocument;
    use crate::workspace::Workspace;

    const TEXT: &str = "[a](https://ok.example/x#frag) [b](https://gone.example/) [c](https://slow.example/) [d](https://limit.example/) [e](https://skip.example/a)\n";

    fn ws() -> Workspace {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(path("0001-x.md"), TEXT));
        ws
    }

    fn config() -> Config {
        let mut c = Config::default();
        c.links.exclude = vec!["https://skip.example/".into()];
        c
    }

    #[test]
    fn disabled_network_is_silent() {
        assert!(run_workspace("MG305", &ws(), config(), &ResourceResults::disabled()).is_empty());
    }

    #[test]
    fn requirements_are_deduplicated_without_fragments_and_exclusions() {
        let linter = Linter::new(config()).expect("config");
        let urls: Vec<_> = linter.requirements(&ws()).urls.into_iter().collect();
        assert_eq!(
            urls,
            vec![
                "https://gone.example/",
                "https://limit.example/",
                "https://ok.example/x",
                "https://slow.example/"
            ]
        );
    }

    #[test]
    fn only_confirmed_failures_are_diagnostics() {
        let mut results = ResourceResults::enabled();
        results.insert("https://ok.example/x", ResourceOutcome::Valid);
        results.insert(
            "https://gone.example/",
            ResourceOutcome::Invalid {
                reason: "HTTP 404".into(),
            },
        );
        results.insert("https://slow.example/", ResourceOutcome::Timeout);
        let d = run_workspace("MG305", &ws(), config(), &results);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.contains("HTTP 404"));

        let mut c = config();
        c.lint.select = vec!["MG305".into()];
        let report = Linter::new(c)
            .expect("config")
            .check_workspace(&ws(), &results);
        let reasons: Vec<_> = report.skipped.iter().map(|s| s.reason.clone()).collect();
        assert_eq!(reasons.len(), 2, "{reasons:?}");
        assert!(reasons.iter().any(|r| r.contains("timed out")));
        assert!(reasons.iter().any(|r| r.contains("not checked")));
    }

    #[test]
    fn yadr_string_values() {
        let mut ws = Workspace::new();
        ws.add_target(SourceDocument::new(
            path("0001-x.yaml"),
            "more-information: |\n  See <https://gone.example/> and [ok](https://ok.example/).\n",
        ));
        let mut c = crate::rules::testing::yadr_config();
        c.links.network = true;
        let urls: Vec<_> = Linter::new(c.clone())
            .expect("config")
            .requirements(&ws)
            .urls
            .into_iter()
            .collect();
        assert_eq!(urls, vec!["https://gone.example/", "https://ok.example/"]);
        let mut results = ResourceResults::enabled();
        results.insert("https://ok.example/", ResourceOutcome::Valid);
        results.insert(
            "https://gone.example/",
            ResourceOutcome::Invalid {
                reason: "HTTP 404".into(),
            },
        );
        let d = run_workspace("MG305", &ws, c, &results);
        assert_eq!(crate::rules::testing::positions(&d), vec![(2, 7)]);
    }
}
