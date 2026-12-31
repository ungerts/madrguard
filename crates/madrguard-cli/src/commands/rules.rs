//! `rules` and `explain`: information about the registered rules.

use std::collections::BTreeSet;

use madrguard_core::config::{matching_rules, suggest_rule};
use madrguard_core::rules::{Rule, find, registry};
use madrguard_fs::display::text_on_one_line;

use crate::cli::{ExplainArgs, RulesArgs, RulesFormat};
use crate::output::write_stdout;
use crate::{CliError, exit, render};

/// Runs `rules`.
pub(crate) fn list(args: &RulesArgs) -> Result<u8, CliError> {
    let rules = select(&args.selectors)?;
    let text = match args.format {
        RulesFormat::Human => render::rules::table(&rules),
        RulesFormat::Json => render::rules::json(&rules),
        RulesFormat::Markdown => render::rules::markdown(&rules, &args.selectors),
    };
    write_stdout(&text)?;
    Ok(exit::SUCCESS)
}

/// The rules that any of the selectors matches, in registry order; all rules if
/// there is no selector.
fn select(selectors: &[String]) -> Result<Vec<&'static Rule>, CliError> {
    if selectors.is_empty() {
        return Ok(registry().to_vec());
    }
    let mut selected = BTreeSet::new();
    for selector in selectors {
        let rules = matching_rules(selector);
        if rules.is_empty() {
            let suggestion = suggest_rule(selector.trim());
            return Err(unknown("rule selector", selector, suggestion));
        }
        selected.extend(rules.iter().map(|rule| rule.meta.id));
    }
    let rules = registry().iter().copied();
    Ok(rules.filter(|r| selected.contains(r.meta.id)).collect())
}

/// Runs `explain`.
pub(crate) fn explain(args: &ExplainArgs) -> Result<u8, CliError> {
    if let Some(rule) = find(&args.rule) {
        write_stdout(&render::rules::explain(rule))?;
        return Ok(exit::SUCCESS);
    }
    let selector = args.rule.trim();
    let suggestion = match matching_rules(selector).as_slice() {
        [] => suggest_rule(selector),
        // Not explained: a new rule could make the prefix ambiguous.
        [rule] => Some(rule.meta.id),
        rules => {
            let selector = text_on_one_line(selector);
            return Err(CliError::Usage(format!(
                "`{selector}` matches {} rules, but `explain` takes one; run `madrguard rules \
                 {selector}` to list them",
                rules.len()
            )));
        }
    };
    Err(unknown("rule", &args.rule, suggestion))
}

fn unknown(what: &str, value: &str, suggestion: Option<&str>) -> CliError {
    let suggestion = suggestion.map_or_else(String::new, |s| format!(" (did you mean `{s}`?)"));
    let value = text_on_one_line(value);
    CliError::Usage(format!(
        "unknown {what} `{value}`{suggestion}; run `madrguard rules` to list all rules"
    ))
}
