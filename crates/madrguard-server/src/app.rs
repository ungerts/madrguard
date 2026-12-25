//! Routes and everything that applies to all of them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tokio::sync::Semaphore;
use tower_http::compression::CompressionLayer;
use uuid::Uuid;

use crate::api;
use crate::auth::{self, Authenticator, Scope};
use crate::config::ServerConfig;
use crate::log::{self, ClientId};
use crate::problem::Problem;

const FLOW_ID: HeaderName = HeaderName::from_static("x-flow-id");

/// State shared by all requests.
#[derive(Debug, Clone)]
pub(crate) struct App {
    pub(crate) authenticator: Option<Arc<Authenticator>>,
    /// Limits the analysis requests in progress.
    pub(crate) requests: Arc<Semaphore>,
    /// Limits the analyses that run at the same time.
    pub(crate) analyses: Arc<Semaphore>,
    /// Prefix of links, without a slash at the end.
    pub(crate) base_url: Arc<str>,
    timeout: Duration,
}

impl App {
    pub(crate) fn new(config: &ServerConfig) -> Result<Self, String> {
        let http = &config.server;
        let authenticator = config.auth.as_ref().map(Authenticator::new).transpose()?;
        let base_url = http.public_url.as_deref().unwrap_or_default();
        Ok(Self {
            authenticator: authenticator.map(Arc::new),
            requests: Arc::new(Semaphore::new(http.max_concurrent_requests)),
            analyses: Arc::new(Semaphore::new(http.analyses())),
            base_url: base_url.trim_end_matches('/').into(),
            timeout: http.request_timeout(),
        })
    }

    pub(crate) fn router(self, max_body_bytes: usize) -> Router {
        let require = |scope| {
            middleware::from_fn_with_state((self.authenticator.clone(), scope), auth::require)
        };
        // Layers added later run earlier: authentication precedes everything
        // that takes up resources.
        let analysis = Router::new()
            .route(
                "/lint-reports",
                post(api::create_lint_report)
                    .layer(middleware::from_fn_with_state(self.clone(), admit))
                    .layer(require(Scope::WriteLintReports)),
            )
            .route(
                "/parsed-documents",
                post(api::create_parsed_document)
                    .layer(middleware::from_fn_with_state(self.clone(), admit))
                    .layer(require(Scope::WriteDocuments)),
            )
            .route(
                "/fixed-documents",
                post(api::create_fixed_document)
                    .layer(middleware::from_fn_with_state(self.clone(), admit))
                    .layer(require(Scope::WriteDocuments)),
            )
            .layer(DefaultBodyLimit::max(max_body_bytes));
        let rules = Router::new()
            .route("/rules", get(api::list_rules))
            .route("/rules/{rule_id}", get(api::get_rule))
            .route_layer(require(Scope::ReadRules));
        let operations = Router::new()
            .route("/openapi.yaml", get(api::get_specification))
            .route("/health/live", get(api::get_liveness))
            .route("/health/ready", get(api::get_readiness));
        analysis
            .merge(rules)
            .merge(operations)
            .fallback(|| async { Problem::new(StatusCode::NOT_FOUND, "there is no such resource") })
            .method_not_allowed_fallback(|| async {
                Problem::new(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "the resource does not support this method",
                )
            })
            .layer(CompressionLayer::new())
            .layer(middleware::from_fn_with_state(self.clone(), observe))
            .with_state(self)
    }
}

/// Rejects analysis requests beyond the limit before their bodies are read.
async fn admit(State(app): State<App>, request: Request, next: Next) -> Response {
    match app.requests.try_acquire() {
        Ok(_permit) => next.run(request).await,
        Err(_) => Problem::unavailable("too many requests in progress", 1).into_response(),
    }
}

/// Assigns the flow ID, limits the duration and logs the result.
async fn observe(State(app): State<App>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let flow_id = flow_id(request.headers());
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let mut response = tokio::time::timeout(app.timeout, next.run(request))
        .await
        .unwrap_or_else(|_| Problem::unavailable("the request took too long", 1).into_response());
    log::request(
        &method,
        &path,
        response.status(),
        started.elapsed(),
        flow_id.to_str().unwrap_or_default(),
        response.extensions().get::<ClientId>(),
    );
    response.headers_mut().insert(FLOW_ID, flow_id);
    response
}

/// The flow ID of the request if it is well-formed, otherwise a new one.
fn flow_id(headers: &HeaderMap) -> HeaderValue {
    headers
        .get(FLOW_ID)
        .filter(|value| {
            (1..=128).contains(&value.len())
                && value
                    .as_bytes()
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"/+_-=".contains(b))
        })
        .cloned()
        .unwrap_or_else(|| {
            HeaderValue::try_from(Uuid::new_v4().to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("unknown"))
        })
}
