//! The madrguard command-line application.
//!
//! A thin imperative shell around `madrguard-core`: it parses arguments,
//! discovers configuration and files, reads input, satisfies the engine's
//! requirements from disk (and, if enabled, the network), renders reports,
//! and maps results to exit codes.

pub mod cli;
mod commands;
mod fix;
pub mod network;
mod output;
pub mod render;
mod selection;
mod staged;

use std::path::Path;

use clap::Parser;
use madrguard_core::{Analysis, Severity};
use madrguard_fs::FsError;
use thiserror::Error;

use cli::{Cli, Command};
use fix::Fixes;
use network::{HttpChecker, UrlChecker};

/// Process exit codes.
pub mod exit {
    /// No findings at or above the failure threshold.
    pub const SUCCESS: u8 = 0;
    /// Findings at or above the failure threshold.
    pub const VIOLATIONS: u8 = 1;
    /// Invalid invocation, paths of different projects, configuration error,
    /// no active rule, an input that could not be analyzed, no file to check
    /// (unless `--allow-empty`), applicable checks of which none could be
    /// performed, or a fix or a report that could not be written.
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
    /// Adds what a run with `--fix` had changed before the error.
    fn after_fixes(self, fixes: &Fixes) -> Self {
        let add = |message: String| fixes.append_to(&message);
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
        Command::Rules(args) => commands::rules::list(&args),
        Command::Explain(args) => commands::rules::explain(&args),
        Command::Check(args) => commands::check::run(&args, cwd, make_checker),
        Command::Lsp(_) => match madrguard_lsp::run_stdio() {
            Ok(madrguard_lsp::Exit::AfterShutdown) => Ok(exit::SUCCESS),
            Ok(madrguard_lsp::Exit::WithoutShutdown) => Ok(exit::VIOLATIONS),
            Err(e) => Err(CliError::Io(format!("language server: {e}"))),
        },
    }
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
