//! The madrguard command-line application.
//!
//! A thin imperative shell around `madrguard-core`: it parses arguments,
//! discovers configuration and files, reads input, satisfies the engine's
//! requirements from disk (and, if enabled, the network), renders reports,
//! and maps results to exit codes.

pub mod cli;
pub mod network;
mod output;
pub mod render;
mod selection;
mod staged;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use clap::Parser;
use madrguard_core::{
    Analysis, CalendarDate, Linter, RelPath, Report, ResourceResults, Severity, Workspace,
    apply_fixes,
};
use madrguard_fs::{FsError, current_date, load, project};
use thiserror::Error;

use cli::{CheckArgs, CheckFormat, Cli, Command, RulesFormat};
use network::{HttpChecker, UrlChecker};
use render::RenderContext;

/// Process exit codes.
pub mod exit {
    /// No findings at or above the failure threshold.
    pub const SUCCESS: u8 = 0;
    /// Findings at or above the failure threshold.
    pub const VIOLATIONS: u8 = 1;
    /// Invalid invocation, paths of different projects, configuration error,
    /// no active rule, an input that could not be analyzed, no file to check
    /// (unless `--allow-empty`), applicable checks of which none could be
    /// performed, or a report that could not be written.
    pub const ERROR: u8 = 2;
}

/// Errors that abort a run (exit code 2).
#[derive(Debug, Error)]
pub enum CliError {
    /// Invalid arguments.
    #[error("{0}")]
    Usage(String),
    /// Invalid configuration.
    #[error("{0}")]
    Config(String),
    /// I/O failure.
    #[error("{0}")]
    Io(String),
}

impl CliError {
    /// Adds how many fixes a run with `--fix` had applied before the error.
    fn after_fixes(self, applied: usize) -> Self {
        let add = |message: String| match applied {
            0 => format!("{message}; no fixes were applied"),
            1 => format!("{message}; 1 fix was already applied"),
            n => format!("{message}; {n} fixes were already applied"),
        };
        match self {
            CliError::Usage(message) => CliError::Usage(add(message)),
            CliError::Config(message) => CliError::Config(add(message)),
            CliError::Io(message) => CliError::Io(add(message)),
        }
    }
}

impl From<FsError> for CliError {
    fn from(error: FsError) -> Self {
        match error {
            FsError::Path(message) => CliError::Usage(message),
            FsError::Config { message, .. } => CliError::Config(message),
            FsError::Io(message) => CliError::Io(message),
        }
    }
}

/// Runs the application with the process environment and returns the exit code.
#[must_use]
pub fn main() -> u8 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() {
                exit::ERROR
            } else {
                exit::SUCCESS
            };
        }
    };
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(e) => {
            eprintln!("error: cannot determine the current directory: {e}");
            return exit::ERROR;
        }
    };
    let checker = HttpChecker::new;
    match run(cli, &cwd, &checker) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            exit::ERROR
        }
    }
}

/// Runs a parsed command. `make_checker` creates the URL checker from the
/// effective link settings, so tests can substitute a fake.
///
/// # Errors
///
/// Returns [`CliError`] for usage, configuration and I/O errors.
pub fn run<C: UrlChecker>(
    cli: Cli,
    cwd: &Path,
    make_checker: &dyn Fn(madrguard_core::config::LinksConfig) -> C,
) -> Result<u8, CliError> {
    match cli.command {
        Command::Rules(args) => {
            let text = match args.format {
                RulesFormat::Human => render::rules::table(),
                RulesFormat::Json => render::rules::json(),
                RulesFormat::Markdown => render::rules::markdown(),
            };
            write_stdout(&text)?;
            Ok(exit::SUCCESS)
        }
        Command::Explain(args) => match madrguard_core::rules::find(&args.rule) {
            Some(rule) => {
                write_stdout(&render::rules::explain(rule))?;
                Ok(exit::SUCCESS)
            }
            None => Err(CliError::Usage(format!(
                "unknown rule `{}`; run `madrguard rules` to list all rules",
                args.rule
            ))),
        },
        Command::Check(args) => check(&args, cwd, make_checker),
        Command::Lsp(_) => match madrguard_lsp::run_stdio() {
            Ok(madrguard_lsp::Exit::AfterShutdown) => Ok(exit::SUCCESS),
            Ok(madrguard_lsp::Exit::WithoutShutdown) => Ok(exit::VIOLATIONS),
            Err(e) => Err(CliError::Io(format!("language server: {e}"))),
        },
    }
}

fn check<C: UrlChecker>(
    args: &CheckArgs,
    cwd: &Path,
    make_checker: &dyn Fn(madrguard_core::config::LinksConfig) -> C,
) -> Result<u8, CliError> {
    let uses_stdin = args.paths.iter().any(|p| p.as_os_str() == "-");
    if uses_stdin && args.paths.len() > 1 {
        return Err(CliError::Usage(
            "`-` (stdin) cannot be combined with other paths".into(),
        ));
    }
    if uses_stdin && args.fix {
        return Err(CliError::Usage("--fix cannot be used with stdin".into()));
    }
    if args.stdin_filename.is_some() && !uses_stdin {
        return Err(CliError::Usage(
            "--stdin-filename requires `-` as path".into(),
        ));
    }

    let stdin_path = args
        .stdin_filename
        .as_ref()
        .map(|p| project::absolute(cwd, p));
    let (config, root) = (args.config.as_deref(), args.root.as_deref());
    // Before the first side effect: all paths have to belong to one project.
    let (project, paths) = if uses_stdin {
        let start = stdin_path.as_deref().unwrap_or(cwd);
        (project::load(cwd, start, config, root)?, Vec::new())
    } else {
        project::load_shared(cwd, &args.paths, config, root)?
    };

    // Explicit CLI overrides have the highest precedence.
    let mut config = project.config.clone();
    if let Some(select) = &args.select {
        config.lint.select.clone_from(select);
    }
    config.lint.ignore.extend(args.ignore.iter().cloned());
    if let Some(fail_on) = args.fail_on {
        config.lint.fail_on = fail_on;
    }
    if args.check_links {
        config.links.network = true;
    }
    let linter = Linter::new(config).map_err(|e| CliError::Config(e.to_string()))?;
    // Part of validating the configuration, so before any input is read.
    selection::require_active_rule(args, &project, &linter)?;
    let config = linter.config().clone();

    let mut inputs = load::discover(&project.root, &paths, &config)?;
    if uses_stdin {
        let logical = match &stdin_path {
            Some(path) => project::to_rel(&project.root, path).ok_or_else(|| {
                CliError::Usage("--stdin-filename lies outside the project root".into())
            })?,
            None => RelPath::new("stdin.md").map_err(|e| CliError::Usage(e.to_string()))?,
        };
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| CliError::Io(format!("cannot read stdin: {e}")))?;
        let path = project::to_abs(&project.root, &logical);
        inputs.files.insert(logical.clone(), path);
        inputs.buffers.insert(logical, text.into());
    }
    if inputs.files.is_empty() {
        // Checking nothing must not look like a passing check, for example
        // when `files.include` does not match the given directory.
        if !args.allow_empty {
            let config = project.config_path.as_ref().map_or_else(
                || "built-in defaults".to_owned(),
                |p| format!("`{}`", p.display()),
            );
            return Err(CliError::Usage(format!(
                "no ADR files found to check (project root `{}`, configuration {config}); \
                 check the paths, `files.include` and `files.formats`, or pass --allow-empty",
                project.root.display()
            )));
        }
        if !args.quiet {
            eprintln!("warning: no ADR files found to check");
        }
    }

    // Before the first side effect: fixes, network access, the report itself.
    let output_file = args.output.as_ref().map(|p| project::absolute(cwd, p));
    if let Some(target) = &output_file {
        output::reject_input_as_target(
            target,
            &project,
            &inputs,
            &linter,
            uses_stdin && stdin_path.is_none(),
        )?;
        output::check_target(target, args.force)?;
    }

    let checker = make_checker(config.links.clone());
    let today = args.today.or_else(current_date);
    // With --fix: apply fixes and re-analyze until nothing changes (fixes may
    // be skipped when they overlap), with a bound against oscillation. The
    // network is only consulted in the final pass.
    const MAX_FIX_PASSES: usize = 10;
    let mut fixes_applied = 0;
    if args.fix {
        for _ in 0..MAX_FIX_PASSES {
            let (workspace, analysis) =
                analyze::<C>(&linter, &project.root, &inputs, today, None, true);
            let applied = apply_all_fixes(&project.root, &workspace, &analysis.report)?;
            fixes_applied += applied;
            if applied == 0 {
                break;
            }
            inputs = load::discover(&project.root, &paths, &config)?;
        }
    }
    let (workspace, analysis) = analyze(
        &linter,
        &project.root,
        &inputs,
        today,
        Some(&checker),
        args.quiet,
    );
    let report = &analysis.report;

    let project_dir = project::dir_in_repository(&project.root);
    let ctx = RenderContext {
        root: &project.root,
        project_dir: &project_dir,
        cwd,
        workspace: &workspace,
        fail_on: config.lint.fail_on,
        quiet: args.quiet,
        verbose: args.verbose,
        fixes_applied,
        all_skipped: analysis.all_skipped(),
    };
    let output = render::renderer(args.format).render(report, &ctx);
    match &output_file {
        Some(target) => {
            let written = output::write(target, &output, args.force);
            if args.fix {
                written.map_err(|e| e.after_fixes(fixes_applied))?;
            } else {
                written?;
            }
        }
        None => write_stdout(&output)?,
    }
    if args.format == CheckFormat::Gitlab {
        // The format cannot express failures; do not let them go unnoticed.
        for failure in &report.failures {
            match &failure.path {
                Some(path) => eprintln!("error: {}: {}", ctx.display_path(path), failure.message),
                None => eprintln!("error: {}", failure.message),
            }
        }
    }

    if analysis.all_skipped() {
        // On stderr for every format: not all of them contain skipped checks.
        eprintln!("error: {}", explain_all_skipped(&analysis));
    }

    Ok(exit_code(&analysis, config.lint.fail_on))
}

/// Names the rules that could not be applied and what they lack.
fn explain_all_skipped(analysis: &Analysis) -> String {
    let mut causes = Vec::new();
    let skipped = &analysis.report.skipped;
    if let Some(first) = skipped.first() {
        let rules: BTreeSet<&str> = skipped.iter().map(|s| s.rule_id.as_str()).collect();
        let reasons: BTreeSet<&str> = skipped.iter().map(|s| s.reason.as_str()).collect();
        let more = match reasons.len() - 1 {
            0 => String::new(),
            1 => ", and 1 more reason".to_owned(),
            n => format!(", and {n} more reasons"),
        };
        causes.push(format!("{} skipped ({}{more})", join(rules), first.reason));
    }
    if !analysis.unvalidated.is_empty() {
        causes.push(format!(
            "{} skipped (link checks are off; enable them with --check-links or \
             `links.network = true`)",
            join(analysis.unvalidated.iter().map(|r| r.meta.id))
        ));
    }
    format!(
        "no applicable check could be performed: {}",
        causes.join("; ")
    )
}

fn join<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    ids.into_iter().collect::<Vec<_>>().join(", ")
}

/// Maps the result of an analysis to an exit code.
#[must_use]
pub fn exit_code(analysis: &Analysis, fail_on: Severity) -> u8 {
    if !analysis.report.failures.is_empty() {
        exit::ERROR
    } else if analysis.report.count_at_least(fail_on) > 0 {
        exit::VIOLATIONS
    } else if analysis.all_skipped() {
        exit::ERROR
    } else {
        exit::SUCCESS
    }
}

fn analyze<C: UrlChecker>(
    linter: &Linter,
    root: &Path,
    inputs: &load::Inputs,
    today: Option<CalendarDate>,
    checker: Option<&C>,
    quiet: bool,
) -> (Workspace, Analysis) {
    let (mut workspace, failures) = load::build_workspace(inputs);
    if let Some(today) = today {
        workspace.set_today(today);
    }
    let requirements = linter.requirements(&workspace);
    let mut fs_cache = load::FsCache::new(root);
    load::satisfy(&mut workspace, &requirements, inputs, &mut fs_cache);

    let resources = match checker {
        Some(checker) if linter.config().links.network => {
            let urls: Vec<String> = requirements.urls.iter().cloned().collect();
            if !quiet && !urls.is_empty() {
                eprintln!(
                    "Checking {} external link{}...",
                    urls.len(),
                    if urls.len() == 1 { "" } else { "s" }
                );
            }
            checker.check(&urls)
        }
        _ => ResourceResults::disabled(),
    };
    let mut analysis = linter.analyze(&workspace, &resources);
    analysis.report.failures.extend(failures);
    analysis.report.normalize();
    (workspace, analysis)
}

/// Applies all available fixes; returns the number applied.
fn apply_all_fixes(root: &Path, workspace: &Workspace, report: &Report) -> Result<usize, CliError> {
    let mut by_file: BTreeMap<&RelPath, Vec<&madrguard_core::Fix>> = BTreeMap::new();
    for d in &report.diagnostics {
        if let Some(fix) = &d.fix
            && workspace.is_target(&d.location.path)
        {
            by_file.entry(&d.location.path).or_default().push(fix);
        }
    }
    let mut applied = 0;
    for (path, fixes) in by_file {
        let Some(source) = workspace.source(path) else {
            continue;
        };
        let result = apply_fixes(source.text(), fixes);
        if result.applied > 0 && result.text != source.text() {
            let file = project::to_abs(root, path);
            fs::write(&file, result.text)
                .map_err(|e| CliError::Io(format!("cannot write `{}`: {e}", file.display())))?;
            applied += result.applied;
        }
    }
    Ok(applied)
}

fn write_stdout(text: &str) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => Ok(()),
        // A closed pipe (for example `| head`) is not an error.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(CliError::Io(format!("cannot write to stdout: {e}"))),
    }
}
