//! Reports unknown rules in options and rule selections that cancel each other
//! out.

use madrguard_core::Linter;
use madrguard_core::config::{ConfigError, LintConfig, cancelled_selectors};
use madrguard_fs::display::{config_error, show, text_on_one_line};
use madrguard_fs::project::Project;

use crate::CliError;
use crate::cli::CheckArgs;

/// Names the option instead of the TOML key if a rule selector is unknown.
///
/// Only for errors that appear after the options were applied: the selectors of
/// the file were already validated when it was loaded, so an unknown one can
/// only come from an option.
pub(crate) fn name_option(error: ConfigError) -> ConfigError {
    match error {
        ConfigError::UnknownRule {
            key,
            selector,
            suggestion,
        } => ConfigError::UnknownRule {
            key: match key.as_str() {
                "lint.select" => "--select".to_owned(),
                "lint.ignore" => "--ignore".to_owned(),
                _ => key,
            },
            selector,
            suggestion,
        },
        other => other,
    }
}

/// Rejects a run without any active rule: checking nothing must not look like
/// a passing check. If other rules remain active, only warns about entries of
/// `--select` that have no effect.
///
/// The configuration of `linter` is that of `project` with the options in
/// `args` applied; its `lint.ignore` lists the entries of the file first.
pub(crate) fn require_active_rule(
    args: &CheckArgs,
    project: &Project,
    linter: &Linter,
) -> Result<(), CliError> {
    let lint = &linter.config().lint;
    let cancelled = cancelled_selectors(linter.config()).map_err(|e| {
        // Unreachable: `Linter::new` has validated the selectors.
        CliError::Config(config_error(&e))
    })?;
    let file = project.config_path.as_ref().map_or_else(
        || "the configuration".to_owned(),
        |p| format!("`{}`", show(p)),
    );
    // Names the given entries of `lint.ignore` by their origin.
    let ignores = |indexes: &[usize]| {
        let (from_file, from_args): (Vec<usize>, Vec<usize>) = indexes
            .iter()
            .partition(|&&i| i < project.config.lint.ignore.len());
        let list = |indexes: Vec<usize>| join(indexes.into_iter().map(|i| &lint.ignore[i]));
        let mut origins = Vec::new();
        if !from_args.is_empty() {
            origins.push(format!("`--ignore {}`", list(from_args)));
        }
        if !from_file.is_empty() {
            origins.push(format!("`lint.ignore` ({}) in {file}", list(from_file)));
        }
        origins.join(" and ")
    };

    if !linter.rules().is_empty() {
        if args.select.is_some() && !args.quiet {
            for entry in &cancelled {
                eprintln!(
                    "warning: `--select {}` has no effect: cancelled by {}",
                    text_on_one_line(lint.select[entry.select].trim()),
                    ignores(&entry.ignored_by)
                );
            }
        }
        return Ok(());
    }

    let reason = if lint.select.is_empty() {
        format!("`lint.select` in {file} is empty")
    } else {
        let selected = join(&lint.select);
        let selection = if args.select.is_some() {
            format!("`--select {selected}`")
        } else if lint.select == LintConfig::default().select {
            format!("the default selection ({selected})")
        } else {
            format!("`lint.select` ({selected}) in {file}")
        };
        let mut indexes: Vec<usize> = cancelled.into_iter().flat_map(|c| c.ignored_by).collect();
        indexes.sort_unstable();
        indexes.dedup();
        format!(
            "{selection} is cancelled by {}; ignored rules stay disabled even if they are selected",
            ignores(&indexes)
        )
    };
    Err(CliError::Usage(format!(
        "no rule is active, so nothing would be checked: {reason}"
    )))
}

fn join<'a>(selectors: impl IntoIterator<Item = &'a String>) -> String {
    let selectors: Vec<&str> = selectors.into_iter().map(|s| s.trim()).collect();
    text_on_one_line(&selectors.join(","))
}
