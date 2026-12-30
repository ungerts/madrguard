//! Command-line argument definitions.

use std::path::{Path, PathBuf};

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
    /// List all rules, or those that match the given selectors.
    #[command(
        after_help = "Examples:\n  madrguard rules\n  madrguard rules MG3\n  madrguard rules MG1 broken-external-link --format json"
    )]
    Rules(RulesArgs),
    /// Explain a rule in detail.
    #[command(
        after_help = "Examples:\n  madrguard explain MG108\n  madrguard explain missing-justification"
    )]
    Explain(ExplainArgs),
    /// Run the language server for editors, over stdin and stdout.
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
    /// Files or directories to check; `-` reads one document from stdin. Its
    /// format follows from `--stdin-filename`; without it, the document is read
    /// as MADR (Markdown).
    #[arg(required = true, value_name = "PATH")]
    pub paths: Vec<PathBuf>,

    /// Configuration file [default: nearest madrguard.toml upwards from PATH,
    /// not beyond the root of the enclosing Git repository]. Replaces the
    /// project's own madrguard.toml. If FILE is outside the project, also pass
    /// `--root`, which otherwise defaults to the directory of FILE. Without
    /// this option, all PATHs must lead to the same configuration.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Project root used for project-relative paths and `/`-links
    /// [default: directory of the configuration file, else nearest Git
    /// repository root, else current directory]. All PATHs must be inside.
    /// Does not select a configuration: to check PATHs of several projects in
    /// one run, also pass `--config`.
    #[arg(long, value_name = "DIR")]
    pub root: Option<PathBuf>,

    /// Rules to enable (IDs, ID prefixes or names), replacing `lint.select`.
    #[arg(long, value_delimiter = ',', value_name = "RULES")]
    pub select: Option<Vec<String>>,

    /// Rules to disable (IDs, ID prefixes or names), added to `lint.ignore`.
    /// Ignored rules stay disabled even if they are selected.
    #[arg(long, value_delimiter = ',', value_name = "RULES")]
    pub ignore: Vec<String>,

    /// Minimum severity that makes the run fail [default: lint.fail_on, warning].
    #[arg(long, value_name = "SEVERITY", value_parser = parse_severity)]
    pub fail_on: Option<Severity>,

    /// Validate external http(s) links over the network (opt-in). If
    /// `--no-check-links` is also given, the last one wins.
    #[arg(long, overrides_with = "no_check_links")]
    check_links: bool,

    /// Do not validate external http(s) links, even with `links.network = true`
    /// in the configuration file. If `--check-links` is also given, the last
    /// one wins.
    #[arg(long, overrides_with = "check_links")]
    no_check_links: bool,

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

    /// Write the report to FILE instead of stdout. `-` means stdout, like
    /// omitting the option; for a file named `-`, pass `./-`.
    #[arg(long, short = 'o', value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Overwrite the output file if it exists. Checked documents, documents
    /// read for link checks and the active configuration file are never
    /// overwritten.
    #[arg(long, requires = "output")]
    pub force: bool,

    /// Exit with 0 instead of 2 when no ADR file is found to check. Does not
    /// apply when no rule is active.
    #[arg(long)]
    pub allow_empty: bool,

    /// Path under which the document read from stdin is checked; the file need
    /// not exist. A relative PATH refers to `--root` if given, otherwise to the
    /// current directory. PATH must be inside the project root. Without this
    /// option, checks that need the path are skipped, such as those of file
    /// names (MG5) and relative links; `--verbose` lists them.
    #[arg(long, value_name = "PATH")]
    pub stdin_filename: Option<PathBuf>,

    /// Print only findings: no summary or progress messages.
    #[arg(long, short = 'q')]
    pub quiet: bool,

    /// Show on stderr the project root, the configuration file, the number of
    /// active rules and whether external links are checked, unless `--quiet` is
    /// given. Also list checks that could not be performed (human format).
    #[arg(long, short = 'v')]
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
    /// Rules to list (IDs, ID prefixes such as MG3, or names), separated by
    /// spaces or commas [default: all].
    #[arg(value_name = "SELECTOR", value_delimiter = ',')]
    pub selectors: Vec<String>,

    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value_t = RulesFormat::Human)]
    pub format: RulesFormat,
}

/// Arguments of `explain`.
#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// Rule ID (such as MG101) or name (such as missing-title). To list the
    /// rules of an ID prefix (such as MG1), use `madrguard rules MG1`.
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

fn parse_severity(value: &str) -> Result<Severity, String> {
    value.parse()
}
