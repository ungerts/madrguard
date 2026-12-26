//! The madrguard language server.
//!
//! An adapter between the Language Server Protocol and `madrguard-core`. It
//! keeps the texts open in the editor ([`Connection`] messages arrive in
//! `server`), checks the project they belong to (`state`), and converts
//! findings and fixes to protocol types (`convert`, `position`, `uri`). All
//! analysis is done by the core; files are read through `madrguard-fs`.
//!
//! External links are never checked, whatever the configuration says: an
//! editor must not cause network requests while someone is typing.

mod convert;
mod position;
mod server;
mod state;
mod uri;

use std::io;

use lsp_server::{Connection, ProtocolError};
use thiserror::Error;

pub use server::serve;

/// Errors that end the server.
#[derive(Debug, Error)]
pub enum ServerError {
    /// The client violated the protocol during initialization.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Malformed initialization parameters.
    #[error("invalid initialization parameters: {0}")]
    Parameters(#[from] serde_json::Error),
    /// Reading from or writing to the client failed.
    #[error("cannot communicate with the client: {0}")]
    Io(#[from] io::Error),
}

/// How the client ended the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Regularly: a `shutdown` request, then the connection ended.
    AfterShutdown,
    /// Without a `shutdown` request.
    WithoutShutdown,
}

/// Runs the server on standard input and output until the client ends the
/// session. Messages for humans go to standard error.
///
/// # Errors
///
/// Returns [`ServerError`] if the session cannot be initialized or the
/// communication fails.
pub fn run_stdio() -> Result<Exit, ServerError> {
    let (connection, threads) = Connection::stdio();
    let exit = serve(&connection)?;
    // The writer thread ends when the last sender is gone.
    drop(connection);
    threads.join()?;
    Ok(exit)
}
