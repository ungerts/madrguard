//! The operations of the API.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, Path, Query, Request, State};
use axum::http::header::{ACCEPT, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use madrguard_core::input::{ConfigInput, WorkspaceInput};
use madrguard_core::output::sarif::SarifLog;
use madrguard_core::output::{AdrOutput, ReportOutput, RuleEntry, rule_entries};
use madrguard_core::{
    CalendarDate, Fix, RelPath, ResourceOutcome, ResourceResults, SourceDocument, apply_fixes,
    formats,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::app::App;
use crate::log;
use crate::problem::Problem;

const SARIF: &str = "application/sarif+json";

/// Maximum number of fixes in a request and of edits in a fix. Finding
/// overlaps takes quadratic time.
const MAX_FIXES: usize = 10_000;

/// The API specification.
pub const SPECIFICATION: &str = include_str!("../openapi.yaml");

/// A JSON request body; errors are reported as problems.
pub(crate) struct Body<T>(T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, state: &S) -> Result<Self, Problem> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                // The API guidelines rule out 422.
                let status = match &rejection {
                    JsonRejection::JsonDataError(_) => StatusCode::BAD_REQUEST,
                    other => other.status(),
                };
                Err(Problem::new(status, rejection.body_text()))
            }
        }
    }
}

/// Runs an analysis outside of the threads that serve connections. The
/// permit is held until the analysis ends, even if the request has timed out.
async fn analyze<T: Send + 'static>(
    analyses: &Arc<Semaphore>,
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let permit = Arc::clone(analyses)
        .acquire_owned()
        .await
        .map_err(|_| Problem::internal())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .unwrap_or_else(|_| {
        log::event("an analysis ended unexpectedly");
        Err(Problem::internal())
    })
}

fn to_json<T: Serialize>(value: &T) -> Result<Vec<u8>, Problem> {
    serde_json::to_vec(value).map_err(|_| Problem::internal())
}

fn json_response(content_type: &'static str, body: Vec<u8>) -> Response {
    (
        [(CONTENT_TYPE, HeaderValue::from_static(content_type))],
        body,
    )
        .into_response()
}

/// `POST /lint-reports`
pub(crate) async fn create_lint_report(
    State(app): State<App>,
    headers: HeaderMap,
    Body(mut input): Body<WorkspaceInput>,
) -> Result<Response, Problem> {
    let content_type = report_type(&headers).ok_or_else(|| {
        Problem::new(
            StatusCode::NOT_ACCEPTABLE,
            format!("reports are available as application/json and {SARIF}"),
        )
    })?;
    if input.targets.is_empty() {
        // Checking nothing must not look like a passing check.
        return Err(Problem::bad_request(
            "`targets` must contain at least one document",
        ));
    }
    input.today = input.today.or_else(current_date);
    let body = analyze(&app.analyses, move || {
        let (linter, workspace) = input.into_parts().map_err(invalid_configuration)?;
        let mut resources = ResourceResults::enabled();
        for url in linter.requirements(&workspace).urls {
            let reason = "the service does not open external links".to_owned();
            resources.insert(url, ResourceOutcome::NotChecked { reason });
        }
        let report = linter.check_workspace(&workspace, &resources);
        let fail_on = linter.config().lint.fail_on;
        if content_type == SARIF {
            to_json(&SarifLog::new(&report, fail_on, 0))
        } else {
            to_json(&ReportOutput::new(&report, fail_on, 0))
        }
    })
    .await?;
    let mut response = json_response(content_type, body);
    response
        .headers_mut()
        .append(VARY, HeaderValue::from_static("accept"));
    Ok(response)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ParseRequest {
    path: RelPath,
    text: String,
    config: Option<ConfigInput>,
}

/// `POST /parsed-documents`
pub(crate) async fn create_parsed_document(
    State(app): State<App>,
    Body(input): Body<ParseRequest>,
) -> Result<Response, Problem> {
    let body = analyze(&app.analyses, move || {
        let linter = ConfigInput::linter(input.config).map_err(invalid_configuration)?;
        let source = SourceDocument::new(input.path, input.text);
        let format = formats::detect_enabled(&source, &linter.config().files.formats)
            .map_err(|e| Problem::bad_request(e.to_string()))?;
        to_json(&AdrOutput::new(&formats::parse(&source, format)))
    })
    .await?;
    Ok(json_response("application/json", body))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixRequest {
    text: String,
    fixes: Vec<Fix>,
}

#[derive(Debug, Serialize)]
struct FixedDocument {
    text: String,
    applied: usize,
    skipped: usize,
}

/// `POST /fixed-documents`
pub(crate) async fn create_fixed_document(
    State(app): State<App>,
    Body(input): Body<FixRequest>,
) -> Result<Response, Problem> {
    let edits = || input.fixes.iter().flat_map(|fix| &fix.edits);
    if input.fixes.len() > MAX_FIXES || edits().count() > MAX_FIXES {
        return Err(Problem::bad_request(format!(
            "more than {MAX_FIXES} fixes or edits"
        )));
    }
    if edits().any(|edit| edit.span.end < edit.span.start) {
        return Err(Problem::bad_request("a span ends before its start"));
    }
    let body = analyze(&app.analyses, move || {
        let result = apply_fixes(&input.text, &input.fixes);
        to_json(&FixedDocument {
            text: result.text,
            applied: result.applied,
            skipped: result.skipped,
        })
    })
    .await?;
    Ok(json_response("application/json", body))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageQuery {
    cursor: Option<String>,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20
}

#[derive(Debug, Serialize)]
struct RulePage {
    #[serde(rename = "self")]
    this: String,
    first: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    prev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    items: Vec<RuleEntry>,
}

/// `GET /rules`
///
/// A cursor is the ID of the first rule on the page. IDs are stable, so it
/// survives an update of the service.
pub(crate) async fn list_rules(
    State(app): State<App>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Response, Problem> {
    let Query(PageQuery { cursor, limit }) =
        query.map_err(|e| Problem::bad_request(e.body_text()))?;
    if !(1..=100).contains(&limit) {
        return Err(Problem::bad_request("`limit` must be between 1 and 100"));
    }
    let rules = rule_entries();
    let start = match &cursor {
        Some(cursor) => rules
            .iter()
            .position(|r| r.meta.id == cursor)
            .ok_or_else(|| Problem::bad_request("`cursor` is invalid"))?,
        None => 0,
    };
    let link = |index: usize| {
        let cursor = rules
            .get(index)
            .filter(|_| index > 0)
            .map(|r| format!("cursor={}&", r.meta.id))
            .unwrap_or_default();
        format!("{}/rules?{cursor}limit={limit}", app.base_url)
    };
    let end = (start + limit).min(rules.len());
    let page = RulePage {
        this: link(start),
        first: link(0),
        prev: (start > 0).then(|| link(start.saturating_sub(limit))),
        next: (end < rules.len()).then(|| link(end)),
        items: rules[start..end].to_vec(),
    };
    Ok(json_response("application/json", to_json(&page)?))
}

/// `GET /rules/{rule_id}`
pub(crate) async fn get_rule(Path(id): Path<String>) -> Result<Response, Problem> {
    let rule = rule_entries()
        .into_iter()
        .find(|r| r.meta.id == id)
        .ok_or_else(|| Problem::new(StatusCode::NOT_FOUND, "there is no rule with this ID"))?;
    Ok(json_response("application/json", to_json(&rule)?))
}

/// `GET /openapi.yaml`
pub(crate) async fn get_specification() -> Response {
    json_response("application/yaml", SPECIFICATION.into())
}

/// `GET /health/live`
pub(crate) async fn get_liveness() -> Response {
    json_response("application/json", br#"{"status":"ok"}"#.to_vec())
}

/// `GET /health/ready`
pub(crate) async fn get_readiness(State(app): State<App>) -> Result<Response, Problem> {
    if let Some(authenticator) = &app.authenticator {
        authenticator.ready().await?;
    }
    Ok(get_liveness().await)
}

fn invalid_configuration(error: madrguard_core::ConfigError) -> Problem {
    Problem::bad_request(format!("`config`: {error}"))
}

fn current_date() -> Option<CalendarDate> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    CalendarDate::from_unix_days(u32::try_from(elapsed.as_secs() / 86_400).ok()?)
}

/// Chooses the media type of a report by the `Accept` header (RFC 9110):
/// the more specific range decides about a type, the higher weight about the
/// choice, and JSON wins a tie.
fn report_type(headers: &HeaderMap) -> Option<&'static str> {
    let ranges: Vec<(String, f32)> = headers
        .get_all(ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter(|range| !range.trim().is_empty())
        .map(|range| {
            let mut parts = range.split(';').map(str::trim);
            let name = parts.next().unwrap_or_default().to_ascii_lowercase();
            let weight = parts
                .find_map(|p| p.strip_prefix("q=").or_else(|| p.strip_prefix("Q=")))
                .map_or(1.0, |q| q.parse().unwrap_or(0.0));
            (name, weight)
        })
        .collect();
    if ranges.is_empty() {
        return Some("application/json");
    }
    let weight = |media_type: &str| {
        [media_type, "application/*", "*/*"]
            .iter()
            .find_map(|name| ranges.iter().find(|(range, _)| range == name))
            .map_or(0.0, |(_, weight)| *weight)
    };
    let (json, sarif) = (weight("application/json"), weight(SARIF));
    if json > 0.0 && json >= sarif {
        Some("application/json")
    } else if sarif > 0.0 {
        Some(SARIF)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_the_report_format() {
        let json = Some("application/json");
        for (accept, expected) in [
            ("*/*", json),
            ("application/json", json),
            ("application/sarif+json", Some(SARIF)),
            ("Application/SARIF+json", Some(SARIF)),
            (
                "application/json;q=0.5, application/sarif+json",
                Some(SARIF),
            ),
            ("application/sarif+json, */*", json),
            ("application/json;q=0, */*", Some(SARIF)),
            ("text/html, application/*;q=0.8", json),
            ("text/html", None),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(ACCEPT, HeaderValue::from_static(accept));
            assert_eq!(report_type(&headers), expected, "{accept}");
        }
        assert_eq!(report_type(&HeaderMap::new()), json);
    }
}
