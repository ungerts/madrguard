//! Command-line argument definitions.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use madrguard_core::{CalendarDate, Severity};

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
  cat 0007-use-rust.md | madrguard check - --stdin-filename docs/decisions/0007-use-rust.md

Exit codes:
  0  no findings at or above the failure threshold (--fail-on)
  1  findings at or above the failure threshold
  2  invalid invocation, configuration error, an input that could not be analyzed,
     or no ADR file found to check (see --allow-empty)";

const SERVE_HELP: &str = "\
Examples:
  madrguard serve
  madrguard serve --config server.toml

Every setting can also be given as an environment variable, such as
MADRGUARD_SERVER_LISTEN or MADRGUARD_SERVER_AUTH_ISSUER. Without a configured
token issuer, the service only listens on a loopback address.";

/// madrguard: a linter for Architectural Decision Records (MADR).
#[derive(Debug, Parser)]
#[command(name = "madrguard", version, about, long_about = None, propagate_version = true)]
pub struct Cli {
    /// Command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check ADR files or directories.
    #[command(after_help = CHECK_EXAMPLES)]
    Check(CheckArgs),
    /// List all rules.
    Rules(RulesArgs),
    /// Explain a rule in detail.
    #[command(
        after_help = "Examples:\n  madrguard explain MG108\n  madrguard explain missing-justification"
    )]
    Explain(ExplainArgs),
    /// Run the language server for editors, over stdin and stdout.
    Lsp(LspArgs),
    /// Run the web service.
    #[command(after_help = SERVE_HELP)]
    Serve(ServeArgs),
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
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Files or directories to check; `-` reads one document from stdin.
    #[arg(required = true, value_name = "PATH")]
    pub paths: Vec<PathBuf>,

    /// Configuration file [default: nearest madrguard.toml upwards from PATH,
    /// not beyond the root of the enclosing Git repository]. Replaces the
    /// project's own madrguard.toml. If FILE is outside the project, also pass
    /// `--root`, which otherwise defaults to the directory of FILE.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Project root used for project-relative paths and `/`-links
    /// [default: directory of the configuration file, else nearest Git
    /// repository root, else current directory].
    #[arg(long, value_name = "DIR")]
    pub root: Option<PathBuf>,

    /// Rules to enable (IDs, ID prefixes or names), replacing `lint.select`.
    #[arg(long, value_delimiter = ',', value_name = "RULES")]
    pub select: Option<Vec<String>>,

    /// Rules to disable (IDs, ID prefixes or names), added to `lint.ignore`.
    #[arg(long, value_delimiter = ',', value_name = "RULES")]
    pub ignore: Vec<String>,

    /// Minimum severity that makes the run fail [default: lint.fail_on, warning].
    #[arg(long, value_name = "SEVERITY", value_parser = parse_severity)]
    pub fail_on: Option<Severity>,

    /// Validate external http(s) links over the network (opt-in).
    #[arg(long)]
    pub check_links: bool,

    /// Date used as the current date when looking for due reviews (MG207)
    /// [default: current UTC date].
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub today: Option<CalendarDate>,

    /// Apply safe automatic fixes to the checked files.
    #[arg(long)]
    pub fix: bool,

    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = CheckFormat::Human)]
    pub format: CheckFormat,

    /// Write the report to FILE instead of stdout.
    #[arg(long, short = 'o', value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Overwrite the output file if it exists.
    #[arg(long, requires = "output")]
    pub force: bool,

    /// Exit with 0 instead of 2 when no ADR file is found to check.
    #[arg(long)]
    pub allow_empty: bool,

    /// Logical project path of the document read from stdin.
    #[arg(long, value_name = "PATH")]
    pub stdin_filename: Option<PathBuf>,

    /// Print only findings: no summary or progress messages.
    #[arg(long, short = 'q')]
    pub quiet: bool,

    /// Also list checks that could not be performed (human format).
    #[arg(long, short = 'v')]
    pub verbose: bool,
}

/// Arguments of `rules`.
#[derive(Debug, Args)]
pub struct RulesArgs {
    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = RulesFormat::Human)]
    pub format: RulesFormat,
}

/// Arguments of `explain`.
#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// Rule ID (such as MG101) or name (such as missing-title).
    pub rule: String,
}

/// Arguments of `lsp`.
#[derive(Debug, Args)]
pub struct LspArgs {
    /// Communicate over stdin and stdout. This is the default and the only
    /// transport; the option exists because some editors always pass it.
    #[arg(long)]
    pub stdio: bool,
}

/// Arguments of `serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Configuration file of the service (not a `madrguard.toml`).
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Accept requests from other machines without checking tokens.
    #[arg(long)]
    pub insecure_no_auth: bool,
}

fn parse_severity(value: &str) -> Result<Severity, String> {
    value.parse()
}
