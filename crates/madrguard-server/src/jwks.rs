//! Fetching and caching the public keys of the token issuer.
//!
//! Keys are fetched when a request needs them:
//!
//! * They are reused for the cache period. After it they are fetched again;
//!   if that fails, the old ones stay usable for a limited time.
//! * A token that names an unknown key causes a fetch, because the issuer may
//!   have changed its keys. The refresh interval limits how often, so that
//!   made-up key IDs cannot flood the issuer with requests.
//! * Requests that need a fetch at the same time share one.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::{
    AlgorithmParameters, EllipticCurve, Jwk, KeyAlgorithm, KeyOperations, PublicKeyUse,
};
use jsonwebtoken::{Algorithm, DecodingKey};
use reqwest::{Client, Url, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::config::{AuthConfig, is_loopback, key_url};
use crate::log;

/// Maximum size of a response of the issuer.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// A public key for checking signatures.
#[derive(Debug, Clone)]
struct Key {
    id: Option<String>,
    algorithms: Vec<Algorithm>,
    key: DecodingKey,
}

/// Why no key can be returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyError {
    /// The issuer has no such key.
    Unknown,
    /// The keys of the issuer are not available; seconds until the next
    /// attempt to fetch them.
    Unavailable(u64),
}

#[derive(Debug, Default)]
struct State {
    keys: Option<(Arc<[Key]>, Instant)>,
    /// When the last fetch ended and whether it succeeded.
    last_fetch: Option<(Instant, bool)>,
}

/// The keys of one issuer.
#[derive(Debug)]
pub(crate) struct KeyStore {
    source: Source,
    cache_period: Duration,
    max_stale: Duration,
    refresh_interval: Duration,
    state: Mutex<State>,
    /// Held while fetching.
    fetching: tokio::sync::Mutex<()>,
}

/// What the cached keys say about a request for a key.
enum Lookup {
    Found(DecodingKey),
    Failed(KeyError),
    /// Only a fetch can tell. The key is to be used if the fetch fails.
    Fetch(Option<DecodingKey>),
}

impl KeyStore {
    pub(crate) fn new(config: &AuthConfig) -> Result<Self, String> {
        Ok(Self {
            source: Source::new(config)?,
            cache_period: Duration::from_secs(config.jwks_cache_seconds),
            max_stale: Duration::from_secs(config.jwks_max_stale_seconds),
            refresh_interval: Duration::from_secs(config.jwks_refresh_interval_seconds),
            state: Mutex::default(),
            fetching: tokio::sync::Mutex::default(),
        })
    }

    /// The key that a token names in its header. A token without a key ID is
    /// only accepted if there is exactly one key for its algorithm.
    pub(crate) async fn key(
        self: &Arc<Self>,
        id: Option<&str>,
        algorithm: Algorithm,
    ) -> Result<DecodingKey, KeyError> {
        self.find(&|keys| select(keys, id, algorithm)).await
    }

    /// Whether usable keys are available, fetching them if necessary.
    pub(crate) async fn ready(self: &Arc<Self>) -> Result<(), KeyError> {
        self.find(&|keys| keys.first().map(|k| k.key.clone()))
            .await
            .map(|_| ())
    }

    async fn find(
        self: &Arc<Self>,
        select: &(dyn Fn(&[Key]) -> Option<DecodingKey> + Send + Sync),
    ) -> Result<DecodingKey, KeyError> {
        let seen = self.last_fetch();
        let stale = match self.lookup(select) {
            Lookup::Found(key) => return Ok(key),
            Lookup::Failed(error) => return Err(error),
            Lookup::Fetch(stale) => stale,
        };
        // A task of its own, so that a fetch other requests wait for goes on
        // when the client of this one disconnects.
        let store = Arc::clone(self);
        let _ = tokio::spawn(async move { store.fetch(seen).await }).await;
        match self.lookup(select) {
            Lookup::Found(key) => Ok(key),
            Lookup::Failed(error) => Err(error),
            Lookup::Fetch(_) => stale.ok_or(KeyError::Unavailable(self.refresh_interval.as_secs())),
        }
    }

    fn lookup(&self, select: &dyn Fn(&[Key]) -> Option<DecodingKey>) -> Lookup {
        let state = self.state();
        // Time until fetching is allowed again, and the result of the fetch
        // that forbids it.
        let blocked = state.last_fetch.and_then(|(at, succeeded)| {
            let wait = self.refresh_interval.checked_sub(at.elapsed())?;
            (!wait.is_zero()).then_some((wait, succeeded))
        });
        let unavailable =
            |wait: Duration| Lookup::Failed(KeyError::Unavailable(wait.as_secs().max(1)));
        let Some((keys, fetched)) = &state.keys else {
            return match blocked {
                Some((wait, _)) => unavailable(wait),
                None => Lookup::Fetch(None),
            };
        };
        let age = fetched.elapsed();
        let fresh = age < self.cache_period;
        let usable = age < self.cache_period + self.max_stale;
        match (select(keys).filter(|_| usable), blocked) {
            (Some(key), _) if fresh => Lookup::Found(key),
            // The cache period is over, but the last attempt has just failed.
            (Some(key), Some((_, false))) => Lookup::Found(key),
            // The cache period is shorter than the refresh interval.
            (Some(key), _) => Lookup::Fetch(Some(key)),
            (None, None) => Lookup::Fetch(None),
            (None, Some((_, true))) if usable => Lookup::Failed(KeyError::Unknown),
            (None, Some((_, true))) => Lookup::Fetch(None),
            (None, Some((wait, false))) => unavailable(wait),
        }
    }

    /// Fetches the keys, unless another request has done so since `seen`.
    async fn fetch(&self, seen: Option<Instant>) {
        let _guard = self.fetching.lock().await;
        if self.last_fetch() != seen {
            return;
        }
        let result = self.source.fetch().await;
        let now = Instant::now();
        let mut state = self.state();
        state.last_fetch = Some((now, result.is_ok()));
        match result {
            Ok(keys) => state.keys = Some((keys.into(), now)),
            Err(error) => {
                drop(state);
                log::event(&format!("cannot fetch the keys of the issuer: {error}"));
            }
        }
    }

    fn last_fetch(&self) -> Option<Instant> {
        self.state().last_fetch.map(|(at, _)| at)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // The state is only ever replaced as a whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn select(keys: &[Key], id: Option<&str>, algorithm: Algorithm) -> Option<DecodingKey> {
    let mut matching = keys
        .iter()
        .filter(|k| k.algorithms.contains(&algorithm) && (id.is_none() || k.id.as_deref() == id));
    let key = matching.next()?;
    if id.is_none() && matching.next().is_some() {
        return None;
    }
    Some(key.key.clone())
}

/// Where the keys come from.
#[derive(Debug)]
struct Source {
    client: Client,
    location: Location,
    algorithms: Vec<Algorithm>,
}

#[derive(Debug)]
enum Location {
    Jwks(Url),
    /// OpenID Connect Discovery.
    Discovery {
        url: Url,
        issuer: String,
    },
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<serde_json::Value>,
}

impl Source {
    fn new(config: &AuthConfig) -> Result<Self, String> {
        let location = match &config.jwks_url {
            Some(url) => Location::Jwks(key_url(url)?),
            None => Location::Discovery {
                url: key_url(&format!(
                    "{}/.well-known/openid-configuration",
                    config.issuer.trim_end_matches('/')
                ))?,
                issuer: config.issuer.clone(),
            },
        };
        let timeout = Duration::from_secs(config.jwks_timeout_seconds);
        let mut builder = Client::builder()
            .user_agent(concat!("madrguard/", env!("CARGO_PKG_VERSION")))
            .timeout(timeout)
            .connect_timeout(timeout)
            // A redirect could lead to an address that is not allowed.
            .redirect(redirect::Policy::none());
        let (Location::Jwks(url) | Location::Discovery { url, .. }) = &location;
        if is_loopback(url) {
            builder = builder.no_proxy();
        }
        Ok(Self {
            client: builder.build().map_err(|e| describe(&e))?,
            location,
            algorithms: config.algorithms.clone(),
        })
    }

    async fn fetch(&self) -> Result<Vec<Key>, String> {
        let discovered;
        let url = match &self.location {
            Location::Jwks(url) => url,
            Location::Discovery { url, issuer } => {
                let document: Discovery = self.get(url).await?;
                if document.issuer != *issuer {
                    return Err(format!("{url} describes a different issuer"));
                }
                discovered =
                    key_url(&document.jwks_uri).map_err(|e| format!("`jwks_uri` in {url} {e}"))?;
                &discovered
            }
        };
        let jwks: Jwks = self.get(url).await?;
        // Keys of unknown kinds are normal and do not affect the others.
        let keys: Vec<Key> = jwks
            .keys
            .into_iter()
            .filter_map(|key| self.usable(key))
            .collect();
        if keys.is_empty() {
            return Err(format!("{url} contains no usable key"));
        }
        Ok(keys)
    }

    async fn get<T: DeserializeOwned>(&self, url: &Url) -> Result<T, String> {
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| describe(&e))?;
        if !response.status().is_success() {
            return Err(format!("{url} answered with status {}", response.status()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| describe(&e))? {
            if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err(format!("the response of {url} is too large"));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|e| format!("invalid response of {url}: {e}"))
    }

    /// Converts a key if it is meant for signatures of an accepted algorithm.
    fn usable(&self, key: serde_json::Value) -> Option<Key> {
        let jwk: Jwk = serde_json::from_value(key).ok()?;
        let common = &jwk.common;
        let for_signatures = common
            .public_key_use
            .as_ref()
            .is_none_or(|u| *u == PublicKeyUse::Signature)
            && common
                .key_operations
                .as_ref()
                .is_none_or(|ops| ops.contains(&KeyOperations::Verify));
        if !for_signatures {
            return None;
        }
        let algorithms: Vec<Algorithm> = self
            .algorithms
            .iter()
            .copied()
            .filter(|a| {
                fits(&jwk.algorithm, *a)
                    && common
                        .key_algorithm
                        .is_none_or(|declared| declared == KeyAlgorithm::from(*a))
            })
            .collect();
        if algorithms.is_empty() {
            return None;
        }
        Some(Key {
            id: common.key_id.clone(),
            algorithms,
            key: DecodingKey::from_jwk(&jwk).ok()?,
        })
    }
}

/// Whether a key of this kind can check signatures of the algorithm.
fn fits(key: &AlgorithmParameters, algorithm: Algorithm) -> bool {
    match key {
        AlgorithmParameters::RSA(_) => matches!(
            algorithm,
            Algorithm::RS256
                | Algorithm::RS384
                | Algorithm::RS512
                | Algorithm::PS256
                | Algorithm::PS384
                | Algorithm::PS512
        ),
        AlgorithmParameters::EllipticCurve(p) => match p.curve {
            EllipticCurve::P256 => algorithm == Algorithm::ES256,
            EllipticCurve::P384 => algorithm == Algorithm::ES384,
            _ => false,
        },
        AlgorithmParameters::OctetKeyPair(p) => {
            p.curve == EllipticCurve::Ed25519 && algorithm == Algorithm::EdDSA
        }
        _ => false,
    }
}

/// An error with its causes, which `reqwest` leaves out.
fn describe(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
