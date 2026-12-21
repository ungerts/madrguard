//! The `madrguard` binary.

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(madrguard_cli::main())
}
