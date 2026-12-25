//! Authentication and authorization with bearer tokens.

use std::fmt;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, Validation, decode, decode_header};
use serde_json::{Map, Value};

use crate::config::AuthConfig;
use crate::jwks::{KeyError, KeyStore};
use crate::log::ClientId;
use crate::problem::Problem;

/// Maximum size of a token. Header limits of the HTTP server are larger.
const MAX_TOKEN_BYTES: usize = 16 * 1024;

/// What a token must permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    WriteLintReports,
    WriteDocuments,
    ReadRules,
}

impl Scope {
    fn as_str(self) -> &'static str {
        match self {
            Scope::WriteLintReports => "madrguard.lint-reports.write",
            Scope::WriteDocuments => "madrguard.documents.write",
            Scope::ReadRules => "madrguard.rules.read",
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Checks tokens of one issuer.
#[derive(Debug)]
pub(crate) struct Authenticator {
    keys: Arc<KeyStore>,
    algorithms: Vec<Algorithm>,
    validation: Validation,
    issuer: String,
    scope_claim: String,
}

type Claims = Map<String, Value>;

impl Authenticator {
    pub(crate) fn new(config: &AuthConfig) -> Result<Self, String> {
        let mut validation = Validation {
            algorithms: Vec::new(), // set for each token
            leeway: config.leeway_seconds,
            validate_nbf: true,
            ..Validation::default()
        };
        validation.set_issuer(&[&config.issuer]);
        validation.set_audience(config.audience.as_slice());
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        Ok(Self {
            keys: Arc::new(KeyStore::new(config)?),
            algorithms: config.algorithms.clone(),
            validation,
            issuer: config.issuer.clone(),
            scope_claim: config.scope_claim.clone(),
        })
    }

    /// Whether tokens can be checked.
    pub(crate) async fn ready(&self) -> Result<(), Problem> {
        self.keys.ready().await.map_err(|error| match error {
            KeyError::Unavailable(seconds) => keys_unavailable(seconds),
            KeyError::Unknown => keys_unavailable(1),
        })
    }

    async fn authorize(&self, headers: &HeaderMap, scope: Scope) -> Result<Claims, Problem> {
        let claims = self.authenticate(bearer_token(headers)?).await?;
        if !has_scope(claims.get(&self.scope_claim), scope.as_str()) {
            return Err(Problem::challenge(
                StatusCode::FORBIDDEN,
                format!("the token lacks the scope `{scope}`"),
                format!(
                    "Bearer realm=\"madrguard\", error=\"insufficient_scope\", scope=\"{scope}\""
                ),
            ));
        }
        Ok(claims)
    }

    async fn authenticate(&self, token: &str) -> Result<Claims, Problem> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(invalid_token("the token is too long"));
        }
        let header = decode_header(token).map_err(|_| invalid_token("the token is malformed"))?;
        if !self.algorithms.contains(&header.alg) {
            return Err(invalid_token("the signature algorithm is not accepted"));
        }
        let key = self
            .keys
            .key(header.kid.as_deref(), header.alg)
            .await
            .map_err(|error| match error {
                KeyError::Unknown => invalid_token("the token is signed with an unknown key"),
                KeyError::Unavailable(seconds) => keys_unavailable(seconds),
            })?;
        let mut validation = self.validation.clone();
        validation.algorithms = vec![header.alg];
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|e| invalid_token(reason(e.kind())))?
            .claims;
        // The library also accepts an array that contains the issuer.
        if claims.get("iss").and_then(Value::as_str) != Some(&self.issuer) {
            return Err(invalid_token("the token has a different issuer"));
        }
        Ok(claims)
    }
}

/// Rejects requests without a token that has the scope. Without an
/// authenticator, every request is accepted.
pub(crate) async fn require(
    State((authenticator, scope)): State<(Option<Arc<Authenticator>>, Scope)>,
    request: Request,
    next: Next,
) -> Response {
    let Some(authenticator) = authenticator else {
        return next.run(request).await;
    };
    match authenticator.authorize(request.headers(), scope).await {
        Ok(claims) => {
            let mut response = next.run(request).await;
            // The client, not the user: `sub` may identify a person.
            let client = ["azp", "client_id"]
                .iter()
                .find_map(|name| claims.get(*name)?.as_str());
            if let Some(client) = client {
                response
                    .extensions_mut()
                    .insert(ClientId(client.to_owned()));
            }
            response
        }
        Err(problem) => problem.into_response(),
    }
}

fn bearer_token(headers: &HeaderMap) -> Result<&str, Problem> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let token = match (values.next(), values.next()) {
        (Some(value), None) => value
            .to_str()
            .ok()
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .filter(|token| !token.is_empty()),
        _ => None,
    };
    token.ok_or_else(|| {
        Problem::challenge(
            StatusCode::UNAUTHORIZED,
            "a bearer token is required",
            "Bearer realm=\"madrguard\"",
        )
    })
}

/// `detail` must not contain quotation marks or backslashes.
fn invalid_token(detail: &str) -> Problem {
    Problem::challenge(
        StatusCode::UNAUTHORIZED,
        detail,
        format!(
            "Bearer realm=\"madrguard\", error=\"invalid_token\", error_description=\"{detail}\""
        ),
    )
}

fn keys_unavailable(seconds: u64) -> Problem {
    Problem::unavailable("the keys of the token issuer are not available", seconds)
}

fn reason(kind: &ErrorKind) -> &'static str {
    match kind {
        ErrorKind::InvalidSignature => "the signature is invalid",
        ErrorKind::ExpiredSignature => "the token has expired",
        ErrorKind::ImmatureSignature => "the token is not valid yet",
        ErrorKind::InvalidIssuer => "the token has a different issuer",
        ErrorKind::InvalidAudience => "the token is meant for a different audience",
        ErrorKind::MissingRequiredClaim(_) => "the token lacks one of the claims exp, iss and aud",
        _ => "the token is invalid",
    }
}

/// Whether the claim, a list separated by spaces (RFC 8693) or an array,
/// contains the scope.
fn has_scope(claim: Option<&Value>, scope: &str) -> bool {
    match claim {
        Some(Value::String(scopes)) => scopes.split(' ').any(|s| s == scope),
        Some(Value::Array(scopes)) => scopes.iter().any(|s| s == scope),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn scopes_are_compared_as_a_whole() {
        let has = |claim: Value| has_scope(Some(&claim), "madrguard.rules.read");
        assert!(has(json!("openid madrguard.rules.read")));
        assert!(has(json!(["madrguard.rules.read"])));
        assert!(!has(json!("madrguard.rules.read-write")));
        assert!(!has(json!(["madrguard.rules.read openid"])));
        assert!(!has(json!({ "madrguard.rules.read": true })));
        assert!(!has_scope(None, "madrguard.rules.read"));
    }

    #[test]
    fn exactly_one_bearer_token_is_accepted() {
        let token = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(AUTHORIZATION, value.parse().expect("header"));
            }
            bearer_token(&headers).map(str::to_owned).ok()
        };
        assert_eq!(token(&["Bearer a.b.c"]).as_deref(), Some("a.b.c"));
        assert_eq!(token(&["bearer  a.b.c"]).as_deref(), Some("a.b.c"));
        for invalid in [
            &[][..],
            &["Bearer"],
            &["Bearer "],
            &["Basic YTpi"],
            &["Bearer a", "Bearer b"],
        ] {
            assert_eq!(token(invalid), None, "{invalid:?}");
        }
    }
}
