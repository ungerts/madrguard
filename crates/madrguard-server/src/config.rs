//! Configuration of the service: a TOML file and environment variables.
//!
//! This is separate from `madrguard.toml`, which describes how documents are
//! checked and arrives with each request.

use std::net::{Ipv4Addr, SocketAddr};
use std::thread;
use std::time::Duration;

use jsonwebtoken::Algorithm;
use jsonwebtoken::AlgorithmFamily;
use reqwest::Url;
use serde::Deserialize;
use thiserror::Error;
use toml::{Table, Value};

/// Prefix of all environment variables.
const ENV_PREFIX: &str = "MADRGUARD_SERVER_";

/// An invalid configuration.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ConfigError(String);

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// The complete configuration of the service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// HTTP server.
    pub server: HttpConfig,
    /// Authentication; without it every request is accepted.
    pub auth: Option<AuthConfig>,
}

/// `[server]`: the HTTP server and its limits.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HttpConfig {
    /// Address and port to listen on.
    pub listen: SocketAddr,
    /// URL under which clients reach the service, used in links.
    pub public_url: Option<String>,
    /// Maximum size of a request body.
    pub max_body_bytes: usize,
    /// Maximum duration of a request.
    pub request_timeout_seconds: u64,
    /// Maximum number of analysis requests in progress; more are rejected.
    pub max_concurrent_requests: usize,
    /// Maximum number of analyses running at the same time; 0 stands for the
    /// number of processors.
    pub max_concurrent_analyses: usize,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from((Ipv4Addr::LOCALHOST, 8080)),
            public_url: None,
            max_body_bytes: 1024 * 1024,
            request_timeout_seconds: 30,
            max_concurrent_requests: 64,
            max_concurrent_analyses: 0,
        }
    }
}

impl HttpConfig {
    /// See [`Self::request_timeout_seconds`].
    #[must_use]
    pub fn request_timeout(&self) -> Duration {
        Duration::from_secs(self.request_timeout_seconds)
    }

    /// [`Self::max_concurrent_analyses`] with 0 resolved.
    #[must_use]
    pub fn analyses(&self) -> usize {
        match self.max_concurrent_analyses {
            0 => thread::available_parallelism().map_or(1, usize::from),
            n => n,
        }
    }
}

/// `[auth]`: how bearer tokens are checked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    /// Required value of the claim `iss`.
    pub issuer: String,
    /// Accepted values of the claim `aud`.
    pub audience: OneOrMany,
    /// URL of the JWKS document; found through OpenID Connect Discovery if
    /// absent.
    #[serde(default)]
    pub jwks_url: Option<String>,
    /// Accepted signature algorithms.
    #[serde(default = "default_algorithms")]
    pub algorithms: Vec<Algorithm>,
    /// Tolerance for clocks that differ, applied to `exp` and `nbf`.
    #[serde(default = "default_leeway")]
    pub leeway_seconds: u64,
    /// Claim that contains the scopes.
    #[serde(default = "default_scope_claim")]
    pub scope_claim: String,
    /// How long fetched keys are used before they are fetched again.
    #[serde(default = "default_cache")]
    pub jwks_cache_seconds: u64,
    /// How much longer they are used if fetching fails.
    #[serde(default = "default_max_stale")]
    pub jwks_max_stale_seconds: u64,
    /// Minimum time between two fetches that are not due to the cache period.
    #[serde(default = "default_refresh_interval")]
    pub jwks_refresh_interval_seconds: u64,
    /// Maximum duration of a request for keys.
    #[serde(default = "default_jwks_timeout")]
    pub jwks_timeout_seconds: u64,
}

fn default_algorithms() -> Vec<Algorithm> {
    vec![Algorithm::RS256, Algorithm::ES256]
}

fn default_leeway() -> u64 {
    60
}

fn default_scope_claim() -> String {
    "scope".to_owned()
}

fn default_cache() -> u64 {
    900
}

fn default_max_stale() -> u64 {
    3600
}

fn default_refresh_interval() -> u64 {
    30
}

fn default_jwks_timeout() -> u64 {
    5
}

/// A string or an array of strings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    /// One value.
    One(String),
    /// Several values.
    Many(Vec<String>),
}

impl OneOrMany {
    /// The values.
    #[must_use]
    pub fn as_slice(&self) -> &[String] {
        match self {
            OneOrMany::One(value) => std::slice::from_ref(value),
            OneOrMany::Many(values) => values,
        }
    }
}

/// Type of the value of an environment variable.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Integer,
    /// Values separated by commas.
    List,
}

const VARIABLES: &[(&str, &str, &str, Kind)] = &[
    ("LISTEN", "server", "listen", Kind::Text),
    ("PUBLIC_URL", "server", "public_url", Kind::Text),
    ("MAX_BODY_BYTES", "server", "max_body_bytes", Kind::Integer),
    (
        "REQUEST_TIMEOUT_SECONDS",
        "server",
        "request_timeout_seconds",
        Kind::Integer,
    ),
    (
        "MAX_CONCURRENT_REQUESTS",
        "server",
        "max_concurrent_requests",
        Kind::Integer,
    ),
    (
        "MAX_CONCURRENT_ANALYSES",
        "server",
        "max_concurrent_analyses",
        Kind::Integer,
    ),
    ("AUTH_ISSUER", "auth", "issuer", Kind::Text),
    ("AUTH_AUDIENCE", "auth", "audience", Kind::List),
    ("AUTH_JWKS_URL", "auth", "jwks_url", Kind::Text),
    ("AUTH_ALGORITHMS", "auth", "algorithms", Kind::List),
    (
        "AUTH_LEEWAY_SECONDS",
        "auth",
        "leeway_seconds",
        Kind::Integer,
    ),
    ("AUTH_SCOPE_CLAIM", "auth", "scope_claim", Kind::Text),
    (
        "AUTH_JWKS_CACHE_SECONDS",
        "auth",
        "jwks_cache_seconds",
        Kind::Integer,
    ),
    (
        "AUTH_JWKS_MAX_STALE_SECONDS",
        "auth",
        "jwks_max_stale_seconds",
        Kind::Integer,
    ),
    (
        "AUTH_JWKS_REFRESH_INTERVAL_SECONDS",
        "auth",
        "jwks_refresh_interval_seconds",
        Kind::Integer,
    ),
    (
        "AUTH_JWKS_TIMEOUT_SECONDS",
        "auth",
        "jwks_timeout_seconds",
        Kind::Integer,
    ),
];

impl ServerConfig {
    /// Reads the configuration from TOML text and environment variables,
    /// which take precedence, and validates it.
    ///
    /// Unknown variables that start with `MADRGUARD_SERVER_AUTH_` are errors.
    /// Others are ignored, because Kubernetes defines variables such as
    /// `MADRGUARD_SERVER_PORT` for a service named `madrguard-server`.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TOML, unknown keys and invalid values.
    pub fn load(
        toml: &str,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, ConfigError> {
        let mut table: Table = toml
            .parse()
            .map_err(|e: toml::de::Error| ConfigError::new(e.to_string().trim()))?;
        for (name, value) in env {
            let Some(key) = name.strip_prefix(ENV_PREFIX) else {
                continue;
            };
            let Some((_, section, field, kind)) = VARIABLES.iter().find(|(k, ..)| *k == key) else {
                if key.starts_with("AUTH_") {
                    return Err(ConfigError::new(format!(
                        "unknown environment variable `{name}`"
                    )));
                }
                continue;
            };
            let value = match kind {
                Kind::Text => Value::String(value),
                Kind::Integer => Value::Integer(value.trim().parse().map_err(|_| {
                    ConfigError::new(format!("environment variable `{name}` is not an integer"))
                })?),
                Kind::List => value
                    .split(',')
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(|v| Value::String(v.to_owned()))
                    .collect::<Vec<_>>()
                    .into(),
            };
            table
                .entry(*section)
                .or_insert_with(|| Table::new().into())
                .as_table_mut()
                .ok_or_else(|| ConfigError::new(format!("`{section}` must be a table")))?
                .insert((*field).to_owned(), value);
        }
        let config: Self = Value::Table(table)
            .try_into()
            .map_err(|e: toml::de::Error| ConfigError::new(e.to_string().trim()))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let server = &self.server;
        range(
            "server.max_body_bytes",
            server.max_body_bytes as u64,
            1024,
            64 * 1024 * 1024,
        )?;
        range(
            "server.request_timeout_seconds",
            server.request_timeout_seconds,
            1,
            600,
        )?;
        range(
            "server.max_concurrent_requests",
            server.max_concurrent_requests as u64,
            1,
            10_000,
        )?;
        range(
            "server.max_concurrent_analyses",
            server.max_concurrent_analyses as u64,
            0,
            256,
        )?;
        if let Some(url) = &server.public_url {
            let url = Url::parse(url)
                .map_err(|e| ConfigError::new(format!("`server.public_url` is invalid: {e}")))?;
            if !matches!(url.scheme(), "http" | "https")
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(ConfigError::new(
                    "`server.public_url` must be an http or https URL without query and fragment",
                ));
            }
        }
        self.auth.as_ref().map_or(Ok(()), AuthConfig::validate)
    }
}

impl AuthConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.issuer.is_empty() {
            return Err(ConfigError::new("`auth.issuer` must not be empty"));
        }
        let audience = self.audience.as_slice();
        if audience.is_empty() || audience.iter().any(String::is_empty) {
            return Err(ConfigError::new(
                "`auth.audience` must contain at least one value and no empty ones",
            ));
        }
        if self.scope_claim.is_empty() {
            return Err(ConfigError::new("`auth.scope_claim` must not be empty"));
        }
        if self.algorithms.is_empty() {
            return Err(ConfigError::new("`auth.algorithms` must not be empty"));
        }
        // With a shared secret, everyone who can check a token can issue one.
        if let Some(algorithm) = self
            .algorithms
            .iter()
            .find(|a| a.family() == AlgorithmFamily::Hmac)
        {
            return Err(ConfigError::new(format!(
                "`auth.algorithms` contains {algorithm:?}; only asymmetric algorithms are supported"
            )));
        }
        match &self.jwks_url {
            Some(url) => key_url(url)
                .map(|_| ())
                .map_err(|e| ConfigError::new(format!("`auth.jwks_url` {e}")))?,
            None => key_url(&self.issuer).map(|_| ()).map_err(|e| {
                ConfigError::new(format!(
                    "`auth.issuer` {e}, which is needed to find the keys; or set `auth.jwks_url`"
                ))
            })?,
        }
        range("auth.leeway_seconds", self.leeway_seconds, 0, 600)?;
        range(
            "auth.jwks_cache_seconds",
            self.jwks_cache_seconds,
            1,
            86_400,
        )?;
        range(
            "auth.jwks_max_stale_seconds",
            self.jwks_max_stale_seconds,
            0,
            7 * 86_400,
        )?;
        range(
            "auth.jwks_refresh_interval_seconds",
            self.jwks_refresh_interval_seconds,
            1,
            3600,
        )?;
        range(
            "auth.jwks_timeout_seconds",
            self.jwks_timeout_seconds,
            1,
            60,
        )
    }
}

/// Parses a URL that keys may be fetched from: HTTPS, or HTTP on the same
/// machine. Whoever can change the response could issue tokens.
pub(crate) fn key_url(text: &str) -> Result<Url, String> {
    let url = Url::parse(text).map_err(|e| format!("is not a valid URL ({e})"))?;
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback(&url) => Ok(url),
        _ => Err("must be an https URL".to_owned()),
    }
}

/// Whether a URL refers to this machine.
pub(crate) fn is_loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

fn range(key: &str, value: u64, min: u64, max: u64) -> Result<(), ConfigError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ConfigError::new(format!(
            "`{key}` must be between {min} and {max}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTH: &str = "[auth]\nissuer = \"https://idp.example\"\naudience = \"madrguard\"\n";

    fn load(toml: &str, env: &[(&str, &str)]) -> Result<ServerConfig, String> {
        let env = env.iter().map(|(k, v)| ((*k).into(), (*v).into()));
        ServerConfig::load(toml, env).map_err(|e| e.to_string())
    }

    #[test]
    fn defaults_listen_on_loopback_without_authentication() {
        let config = load("", &[]).expect("valid");
        assert!(config.server.listen.ip().is_loopback());
        assert_eq!(config.auth, None);
        assert!(config.server.analyses() > 0);
    }

    #[test]
    fn environment_overrides_the_file() {
        let config = load(
            &format!("[server]\nlisten = \"127.0.0.1:1\"\n{AUTH}"),
            &[
                ("MADRGUARD_SERVER_LISTEN", "0.0.0.0:9000"),
                ("MADRGUARD_SERVER_AUTH_AUDIENCE", "a, b"),
                ("MADRGUARD_SERVER_AUTH_ALGORITHMS", "EdDSA"),
                ("MADRGUARD_SERVER_AUTH_LEEWAY_SECONDS", "5"),
                // Defined by Kubernetes.
                ("MADRGUARD_SERVER_PORT", "tcp://10.0.0.1:80"),
                ("PATH", "x"),
            ],
        )
        .expect("valid");
        assert_eq!(config.server.listen.port(), 9000);
        let auth = config.auth.expect("auth");
        assert_eq!(auth.audience.as_slice(), ["a", "b"]);
        assert_eq!(auth.algorithms, [Algorithm::EdDSA]);
        assert_eq!(auth.leeway_seconds, 5);
        assert_eq!(auth.issuer, "https://idp.example");
    }

    #[test]
    fn environment_alone_configures_authentication() {
        let config = load(
            "",
            &[
                ("MADRGUARD_SERVER_AUTH_ISSUER", "https://idp.example"),
                ("MADRGUARD_SERVER_AUTH_AUDIENCE", "madrguard"),
            ],
        );
        assert!(config.expect("valid").auth.is_some());
    }

    #[test]
    fn rejects_invalid_settings() {
        let cases = [
            ("[server]\nlisen = 1\n".to_owned(), "lisen"),
            ("[auth]\nissuer = \"https://x\"\n".to_owned(), "audience"),
            (format!("{AUTH}algorithms = [\"HS256\"]\n"), "asymmetric"),
            (format!("{AUTH}algorithms = [\"none\"]\n"), "none"),
            (format!("{AUTH}algorithms = []\n"), "empty"),
            (
                format!("{AUTH}jwks_url = \"http://idp.example/k\"\n"),
                "https",
            ),
            (format!("{AUTH}jwks_url = \"file:///etc/x\"\n"), "https"),
            (format!("{AUTH}leeway_seconds = 100000\n"), "between"),
            (AUTH.replace("https://idp.example", "idp"), "jwks_url"),
            (AUTH.replace("\"madrguard\"", "[]"), "audience"),
            (
                "[server]\npublic_url = \"ftp://x\"\n".to_owned(),
                "public_url",
            ),
        ];
        for (toml, expected) in cases {
            let error = load(&toml, &[]).expect_err(&toml);
            assert!(error.contains(expected), "{toml}: {error}");
        }
        let error = load("", &[("MADRGUARD_SERVER_AUTH_ISSUR", "x")]).expect_err("typo");
        assert!(error.contains("AUTH_ISSUR"));
        let error = load("", &[("MADRGUARD_SERVER_MAX_BODY_BYTES", "1M")]).expect_err("integer");
        assert!(error.contains("integer"));
    }

    #[test]
    fn keys_may_come_from_this_machine_over_http() {
        for url in [
            "http://127.0.0.1:1/k",
            "http://[::1]/k",
            "http://localhost/k",
        ] {
            assert!(key_url(url).is_ok(), "{url}");
        }
        for url in ["http://127.0.0.1.example/k", "http://10.0.0.1/k"] {
            assert!(key_url(url).is_err(), "{url}");
        }
    }
}
