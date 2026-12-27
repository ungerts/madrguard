//! The `madrguard-server` program: arguments, configuration file and exit code.
//!
//! This is the only place of the service that reads a file. Everything else,
//! including the check that the service is protected, is in the library.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use madrguard_server::ServerConfig;

/// Exit code for invalid arguments, an invalid configuration and failures of
/// the service. `clap` uses the same one.
const ERROR: u8 = 2;

const HELP: &str = "\
Examples:
  madrguard-server
  madrguard-server --config server.toml

Every setting can also be given as an environment variable, such as
MADRGUARD_SERVER_LISTEN or MADRGUARD_SERVER_AUTH_ISSUER. Without a configured
token issuer, the service only listens on a loopback address.";

/// madrguard-server: a web service that checks Architectural Decision Records.
#[derive(Debug, Parser)]
#[command(name = "madrguard-server", version, about, long_about = None, after_help = HELP)]
struct Cli {
    /// Configuration file of the service (not a `madrguard.toml`).
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,

    /// Accept requests from other machines without checking tokens.
    #[arg(long)]
    insecure_no_auth: bool,
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(ERROR)
        }
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    let text = cli.config.as_deref().map_or(Ok(String::new()), read)?;
    // Variables that are not valid Unicode cannot be meant for the service.
    let env = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)));
    let config =
        ServerConfig::load(&text, env).map_err(|e| format!("invalid configuration: {e}"))?;
    madrguard_server::run(&config, cli.insecure_no_auth).map_err(|e| e.to_string())
}

#[expect(
    clippy::disallowed_methods,
    reason = "the program reads its configuration file before the service starts (ADR 0020)"
)]
fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| {
        // The absolute path shows which directory a relative one refers to.
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        format!("cannot read `{}`: {e}", path.display())
    })
}
