//! The madrguard web service.
//!
//! An adapter between HTTP and `madrguard-core`. Documents and facts about
//! their project arrive in requests (`api`), all analysis is done by the
//! core, and reports leave in the shape of the CLI's JSON output. The API is
//! specified in [`SPECIFICATION`]. Bearer tokens are checked in `auth` with
//! the keys that `jwks` fetches and caches.
//!
//! The service reads no files and opens no links of documents. Its only
//! outgoing requests fetch the keys of the configured token issuer. The
//! `madrguard-server` program (`main.rs`) reads the configuration file before
//! the service starts.

mod api;
mod app;
mod auth;
pub mod config;
mod jwks;
mod log;
mod problem;

use std::future::Future;
use std::io;

use axum::Router;
use thiserror::Error;
use tokio::net::TcpListener;

pub use api::SPECIFICATION;
pub use config::{ConfigError, ServerConfig};

use app::App;

/// Errors that prevent the service from running.
#[derive(Debug, Error)]
pub enum ServerError {
    /// Requests would be accepted from other machines without a check.
    #[error(
        "refusing to listen on {0} without authentication; configure `[auth]`, listen on a \
         loopback address, or pass --insecure-no-auth"
    )]
    Unprotected(std::net::SocketAddr),
    /// Authentication is configured and switched off at the same time.
    #[error("--insecure-no-auth contradicts the configured `[auth]`")]
    Contradiction,
    /// The client that fetches keys cannot be created.
    #[error("cannot set up authentication: {0}")]
    Authentication(String),
    /// Listening or serving failed.
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Checks that the service does not run without authentication by accident.
///
/// # Errors
///
/// Returns [`ServerError::Unprotected`] or [`ServerError::Contradiction`].
pub fn check_protection(config: &ServerConfig, insecure_no_auth: bool) -> Result<(), ServerError> {
    match &config.auth {
        Some(_) if insecure_no_auth => Err(ServerError::Contradiction),
        None if !insecure_no_auth && !config.server.listen.ip().is_loopback() => {
            Err(ServerError::Unprotected(config.server.listen))
        }
        _ => Ok(()),
    }
}

/// The service as a router, for tests and for embedding.
///
/// # Errors
///
/// Returns [`ServerError::Authentication`] if keys cannot be fetched with the
/// given settings.
pub fn router(config: &ServerConfig) -> Result<Router, ServerError> {
    let app = App::new(config).map_err(ServerError::Authentication)?;
    Ok(app.router(config.server.max_body_bytes))
}

/// Runs the service until the process is asked to stop (Ctrl+C or SIGTERM).
///
/// # Errors
///
/// Returns [`ServerError`] if the service would be unprotected or cannot
/// listen.
pub fn run(config: &ServerConfig, insecure_no_auth: bool) -> Result<(), ServerError> {
    check_protection(config, insecure_no_auth)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(serve(config, stop_signal()));
    // An analysis cannot be interrupted; do not wait for it.
    runtime.shutdown_background();
    result
}

async fn serve(
    config: &ServerConfig,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServerError> {
    let router = router(config)?;
    let listener = TcpListener::bind(config.server.listen).await?;
    log::event(&format!("listening on http://{}", listener.local_addr()?));
    if config.auth.is_none() {
        log::event("warning: authentication is disabled, every request is accepted");
    }
    let (stopping, mut stopped) = tokio::sync::watch::channel(false);
    let server = axum::serve(listener, router).with_graceful_shutdown(async move {
        stop.await;
        log::event("stopping");
        let _ = stopping.send(true);
    });
    // Requests in progress may finish, but not for longer than a request may
    // take: clients that send nothing would otherwise keep the process alive.
    let deadline = async {
        let _ = stopped.wait_for(|stopping| *stopping).await;
        tokio::time::sleep(config.server.request_timeout()).await;
    };
    tokio::select! {
        result = server.into_future() => result?,
        () = deadline => log::event("closing the remaining connections"),
    }
    Ok(())
}

async fn stop_signal() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}
