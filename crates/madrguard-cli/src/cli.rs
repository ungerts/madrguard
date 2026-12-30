//! Command-line argument definitions.

use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use madrguard_core::{CalendarDate, Severity};

/// Name in the output of `--version`. Without it, clap would derive names such
/// as `madrguard-check` for the subcommands.
const PROGRAM: &str = "madrguard";

const EXAMPLES: &str = "\
Examples:
  madrguard check docs/decisions
  madrguard check docs/decisions --fix
  madrguard rules
  madrguard explain MG108

Run `madrguard <COMMAND> --help` for the details of a command.";

const CHECK_EXAMPLES: &str = "\
Examples:
  madrguard check docs/decisions
  madrguard check docs/decisions/0007-use-rust.md
  madrguard check docs/decisions --format json --output report.json
  madrguard check docs/decisions --format github-actions
  madrguard check docs/decisions --format sarif --output madrguard.sarif
  madrguard check docs/decisions --format gitlab --output gl-code-quality-report.json
  madrguard check docs/decisions --select MG1,MG2 --ignore MG113
  madrguard check docs/decisions --check-links
  madrguard check docs/decisions --fix
  cat draft.md | madrguard check -
  cat 0007-use-rust.md | madrguard check - --stdin-filename docs/decisions/0007-use-rust.md
  cat draft.md | madrguard check - --root ../shop --stdin-filename docs/decisions/0008-draft.md

Exit codes:
  0  no findings at or above the failure threshold (--fail-on)
  1  findings at or above the failure threshold
  2  invalid invocation, paths of different projects (see --config and --root),
     configuration error, no active rule (all selected rules are ignored), an
     input that could not be analyzed, no ADR file found to check (see
     --allow-empty), every applicable check was skipped, for example
     --select MG305 without --check-links, or a fix or the report could not be
     written";

/// Linter for Architectural Decision Records (ADRs).
///
/// Checks the structure, metadata, file names and links of ADRs in the format
/// MADR (Markdown) and, if enabled in madrguard.toml, YADR (YAML). Some findings
/// can be fixed automatically.
#[derive(Debug, Parser)]
#[command(name = PROGRAM, version, propagate_version = true, after_long_help = EXAMPLES)]
pub struct Cli {
    /// Command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check ADR files or directories.
    #[command(display_name = PROGRAM, after_long_help = CHECK_EXAMPLES)]
    Check(CheckArgs),
    /// List all rules, or those that match the given selectors.
    #[command(
        display_name = PROGRAM,
        after_long_help = "Examples:\n  madrguard rules\n  madrguard rules MG3\n  madrguard rules MG1 broken-external-link --format json"
    )]
    Rules(RulesArgs),
    /// Explain a rule in detail.
    #[command(
        display_name = PROGRAM,
        after_long_help = "Examples:\n  madrguard explain MG108\n  madrguard explain missing-justification"
    )]
    Explain(ExplainArgs),
    /// Run the language server for editors, over stdin and stdout.
    #[command(display_name = PROGRAM)]
    Lsp(LspArgs),
}

/// Output formats of `check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CheckFormat {
    /// Human-readable text with source excerpts.
    Human,
    /// Structured JSON report.
    Json,
    /// GitHub Actions workflow commands (annotations).
    #[value(alias = "github")]
    GithubActions,
    /// One line per finding: `file:line:column: severity: [ID] message`.
    Errorformat,
    /// SARIF 2.1.0 log, for code scanning services and IDEs.
    Sarif,
    /// GitLab Code Quality report, for findings in merge requests.
    Gitlab,
}

/// Values of `--fail-on`. An enumeration of its own, so that clap can list them
/// without the core depending on clap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FailOn {
    /// Only errors fail the run.
    Error,
    /// Errors and warnings fail the run.
    #[value(alias = "warn")]
    Warning,
    /// Every finding fails the run.
    Info,
}

impl From<FailOn> for Severity {
    fn from(value: FailOn) -> Self {
        match value {
            FailOn::Error => Severity::Error,
            FailOn::Warning => Severity::Warning,
            FailOn::Info => Severity::Info,
        }
    }
}

/// Output formats of `rules`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RulesFormat {
    /// Table.
    Human,
    /// JSON array of rule metadata.
    Json,
    /// Markdown rule reference (used for docs/rules).
    Markdown,
}

/// Arguments of `check`.
///
/// The first paragraph of each option is its line in `-h`; `--help` shows all.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Files or directories to check; `-` reads one document from stdin.
    ///
    /// The format of a document from stdin follows from `--stdin-filename`;
    /// without it, the document is read as MADR (Markdown).
    #[arg(required = true, value_name = "PATH")]
    pub paths: Vec<PathBuf>,

    /// Configuration file [default: nearest madrguard.toml].
    ///
    /// By default, madrguard.toml is searched upwards from PATH, not beyond the
    /// root of the enclosing Git repository. FILE replaces the project's own
    /// madrguard.toml. If FILE is outside the project, also pass `--root`, which
    /// otherwise defaults to the directory of FILE. Without this option, all
    /// PATHs must lead to the same configuration.
    #[arg(long, value_name = "FILE", help_heading = "Project")]
    pub config: Option<PathBuf>,

    /// Project root, for project-relative paths and `/`-links.
    ///
    /// All PATHs must be inside. Does not select a configuration: to check PATHs
    /// of several projects in one run, also pass `--config`. [default: directory
    /// of the configuration file, else nearest Git repository root, else current
    /// directory]
    #[arg(long, value_name = "DIR", help_heading = "Project")]
    pub root: Option<PathBuf>,

    /// Path under which the document from stdin is checked.
    ///
    /// The file need not exist. A relative PATH refers to `--root` if given,
    /// otherwise to the current directory. PATH must be inside the project root.
    /// Without this option, checks that need the path are skipped, such as those
    /// of file names (MG5) and relative links; `--verbose` lists them.
    #[arg(long, value_name = "PATH", help_heading = "Project")]
    pub stdin_filename: Option<PathBuf>,

    /// Rules to enable, replacing `lint.select`.
    ///
    /// RULES are IDs, ID prefixes or names, separated by commas.
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "RULES",
        help_heading = "Rule selection"
    )]
    pub select: Option<Vec<String>>,

    /// Rules to disable, added to `lint.ignore`.
    ///
    /// RULES are IDs, ID prefixes or names, separated by commas. Ignored rules
    /// stay disabled even if they are selected.
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "RULES",
        help_heading = "Rule selection"
    )]
    pub ignore: Vec<String>,

    /// Lowest severity to fail on.
    ///
    /// Findings of this severity or above make the run fail [default:
    /// lint.fail_on, warning].
    #[arg(
        long,
        value_name = "SEVERITY",
        value_enum,
        ignore_case = true,
        help_heading = "Evaluation"
    )]
    pub fail_on: Option<FailOn>,

    /// Exit with 0 instead of 2 when no ADR file is found.
    ///
    /// Does not apply when no rule is active.
    #[arg(long, help_heading = "Evaluation")]
    pub allow_empty: bool,

    /// Current date for due reviews (MG207) [default: current UTC date].
    #[arg(long, value_name = "YYYY-MM-DD", help_heading = "Evaluation")]
    pub today: Option<CalendarDate>,

    /// Validate external http(s) links over the network.
    ///
    /// Off by default. If `--no-check-links` is also given, the last one wins.
    #[arg(long, overrides_with = "no_check_links", help_heading = "Network")]
    check_links: bool,

    /// Do not validate external http(s) links.
    ///
    /// Applies even with `links.network = true` in the configuration file. If
    /// `--check-links` is also given, the last one wins.
    #[arg(long, overrides_with = "check_links", help_heading = "Network")]
    no_check_links: bool,

    /// Apply safe automatic fixes to the checked files.
    #[arg(long, help_heading = "Fixes")]
    pub fix: bool,

    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = CheckFormat::Human, help_heading = "Output")]
    pub format: CheckFormat,

    /// Write the report to FILE instead of stdout.
    ///
    /// `-` means stdout, like omitting the option; for a file named `-`, pass
    /// `./-`.
    #[arg(long, short = 'o', value_name = "FILE", help_heading = "Output")]
    pub output: Option<PathBuf>,

    /// Overwrite the output file if it exists.
    ///
    /// Checked documents, documents read for link checks and the active
    /// configuration file are never overwritten.
    #[arg(long, requires = "output", help_heading = "Output")]
    pub force: bool,

    /// Print only findings: no summary or progress messages.
    ///
    /// Errors are still shown. Cannot be used with `--verbose`.
    #[arg(long, short = 'q', conflicts_with = "verbose", help_heading = "Output")]
    pub quiet: bool,

    /// Show the settings of the run and the skipped checks.
    ///
    /// Shows on stderr the project root, the configuration file, the number of
    /// active rules and whether external links are checked. Also lists checks that
    /// could not be performed (human format). Cannot be used with `--quiet`.
    #[arg(long, short = 'v', help_heading = "Output")]
    pub verbose: bool,
}

impl CheckArgs {
    /// Whether to validate external links; `None` leaves it to `links.network`.
    pub fn link_checks(&self) -> Option<bool> {
        // clap keeps only the last of the two flags.
        match (self.check_links, self.no_check_links) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    }

    /// The file for the report as given; `None` for stdout.
    pub fn output_file(&self) -> Option<&Path> {
        // Not compared as `Path`, which would also accept `-/`.
        self.output.as_deref().filter(|p| p.as_os_str() != "-")
    }
}

/// Arguments of `rules`.
#[derive(Debug, Args)]
pub struct RulesArgs {
    /// Rules to list: IDs, ID prefixes such as MG3, or names [default: all].
    ///
    /// Separate several selectors by spaces or commas.
    #[arg(value_name = "SELECTOR", value_delimiter = ',')]
    pub selectors: Vec<String>,

    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = RulesFormat::Human)]
    pub format: RulesFormat,
}

/// Arguments of `explain`.
#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// Rule ID (such as MG101) or name (such as missing-title).
    ///
    /// To list the rules of an ID prefix (such as MG1), use `madrguard rules MG1`.
    pub rule: String,
}

/// Arguments of `lsp`.
#[derive(Debug, Args)]
pub struct LspArgs {
    /// Communicate over stdin and stdout (default).
    ///
    /// This is the only transport; the option exists because some editors always
    /// pass it.
    #[arg(long)]
    pub stdio: bool,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::Cli;

    /// Finds contradictory definitions, also those that no other test uses.
    #[test]
    fn the_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
