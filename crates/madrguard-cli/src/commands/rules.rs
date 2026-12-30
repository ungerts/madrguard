//! `rules` and `explain`: information about the registered rules.

use crate::cli::{ExplainArgs, RulesArgs, RulesFormat};
use crate::output::write_stdout;
use crate::{CliError, exit, render};

/// Runs `rules`.
pub(crate) fn list(args: &RulesArgs) -> Result<u8, CliError> {
    let text = match args.format {
        RulesFormat::Human => render::rules::table(),
        RulesFormat::Json => render::rules::json(),
        RulesFormat::Markdown => render::rules::markdown(),
    };
    write_stdout(&text)?;
    Ok(exit::SUCCESS)
}

/// Runs `explain`.
pub(crate) fn explain(args: &ExplainArgs) -> Result<u8, CliError> {
    match madrguard_core::rules::find(&args.rule) {
        Some(rule) => {
            write_stdout(&render::rules::explain(rule))?;
            Ok(exit::SUCCESS)
        }
        None => Err(CliError::Usage(format!(
            "unknown rule `{}`; run `madrguard rules` to list all rules",
            args.rule
        ))),
    }
}
