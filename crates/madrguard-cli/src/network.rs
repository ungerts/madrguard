//! Opt-in external link validation (native adapter).
//!
//! The core lists the URLs to check ([`Requirements::urls`], already
//! deduplicated); this adapter checks them and returns
//! [`ResourceResults`]. Properties:
//!
//! * in-process HTTP client, no child processes or native libraries;
//! * bounded concurrency, per-request timeout, redirect limit, bounded
//!   retries for transient failures only;
//! * `HEAD` first, `GET` when a server rejects `HEAD`;
//! * loopback, private, link-local and similar addresses are refused unless
//!   `links.allow_private_hosts` is set. The check applies to literal IPs in
//!   URLs and redirects, and to every address a host name resolves to, so a
//!   public name pointing at an internal address is refused too;
//! * only HTTP 404 and 410 count as broken; everything else that is not a
//!   success is reported as "could not verify".
//!
//! [`Requirements::urls`]: madrguard_core::Requirements::urls

use std::error::Error as StdError;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use madrguard_core::config::LinksConfig;
use madrguard_core::{ResourceOutcome, ResourceResults};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, Method, StatusCode, Url, redirect};
use tokio::sync::Semaphore;

/// Something that validates URLs. Tests use deterministic fakes.
pub trait UrlChecker {
    /// Checks each URL and returns all outcomes.
    fn check(&self, urls: &[String]) -> ResourceResults;
}

/// The HTTP implementation.
#[derive(Debug, Clone)]
pub struct HttpChecker {
    settings: LinksConfig,
}

impl HttpChecker {
    /// Creates a checker with validated link settings.
    #[must_use]
    pub fn new(settings: LinksConfig) -> Self {
        Self { settings }
    }
}

impl UrlChecker for HttpChecker {
    fn check(&self, urls: &[String]) -> ResourceResults {
        let mut results = ResourceResults::enabled();
        if urls.is_empty() {
            return results;
        }
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                for url in urls {
                    results.insert(
                        url.clone(),
                        ResourceOutcome::NotChecked {
                            reason: format!("cannot start HTTP runtime: {e}"),
                        },
                    );
                }
                return results;
            }
        };
        let outcomes = runtime.block_on(check_all(urls.to_vec(), self.settings.clone()));
        for (url, outcome) in outcomes {
            results.insert(url, outcome);
        }
        results
    }
}

async fn check_all(urls: Vec<String>, settings: LinksConfig) -> Vec<(String, ResourceOutcome)> {
    let client = match build_client(&settings) {
        Ok(c) => c,
        Err(e) => {
            return urls
                .into_iter()
                .map(|u| {
                    (
                        u,
                        ResourceOutcome::NotChecked {
                            reason: format!("cannot create HTTP client: {e}"),
                        },
                    )
                })
                .collect();
        }
    };
    let semaphore = Arc::new(Semaphore::new(settings.max_concurrent));
    let settings = Arc::new(settings);
    let mut tasks = tokio::task::JoinSet::new();
    for (index, url) in urls.into_iter().enumerate() {
        let client = client.clone();
        let semaphore = Arc::clone(&semaphore);
        let settings = Arc::clone(&settings);
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await;
            let outcome = check_with_retries(&client, &url, &settings).await;
            (index, url, outcome)
        });
    }
    let mut outcomes = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        if let Ok(result) = joined {
            outcomes.push(result);
        }
    }
    outcomes.sort_by_key(|(index, _, _)| *index);
    outcomes
        .into_iter()
        .map(|(_, url, outcome)| (url, outcome))
        .collect()
}

fn build_client(settings: &LinksConfig) -> reqwest::Result<Client> {
    let allow_private = settings.allow_private_hosts;
    let max_redirects = settings.max_redirects;
    let policy = redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            attempt.error(TooManyRedirects)
        } else if !allow_private
            && attempt
                .url()
                .host_str()
                .and_then(literal_ip)
                .is_some_and(|ip| !is_public(ip))
        {
            attempt.error(BlockedAddress)
        } else {
            attempt.follow()
        }
    });
    let mut builder = Client::builder()
        .user_agent(concat!(
            "madrguard/",
            env!("CARGO_PKG_VERSION"),
            " (ADR link checker)"
        ))
        .timeout(Duration::from_secs(settings.timeout_seconds))
        .connect_timeout(Duration::from_secs(settings.timeout_seconds))
        .redirect(policy)
        .no_proxy();
    if !allow_private {
        builder = builder.dns_resolver(Arc::new(PublicOnlyResolver));
    }
    builder.build()
}

async fn check_with_retries(client: &Client, url: &str, settings: &LinksConfig) -> ResourceOutcome {
    let mut attempt = 0;
    loop {
        let outcome = check_one(client, url, settings.allow_private_hosts).await;
        let transient = matches!(
            outcome,
            ResourceOutcome::Timeout | ResourceOutcome::Unreachable { .. }
        );
        if !transient || attempt >= settings.max_retries {
            return outcome;
        }
        attempt += 1;
        tokio::time::sleep(Duration::from_millis(250 * 2u64.pow(attempt as u32))).await;
    }
}

/// Checks one URL.
pub async fn check_one(client: &Client, url: &str, allow_private: bool) -> ResourceOutcome {
    let Ok(parsed) = Url::parse(url) else {
        return ResourceOutcome::Invalid {
            reason: "malformed URL".into(),
        };
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return ResourceOutcome::NotChecked {
            reason: format!("unsupported scheme `{}`", parsed.scheme()),
        };
    }
    if !allow_private
        && parsed
            .host_str()
            .and_then(literal_ip)
            .is_some_and(|ip| !is_public(ip))
    {
        return ResourceOutcome::NotChecked {
            reason: "private or loopback address".into(),
        };
    }
    match request(client, Method::HEAD, &parsed).await {
        Ok(status) if needs_get_fallback(status) => {
            match request(client, Method::GET, &parsed).await {
                Ok(status) => classify_status(status),
                Err(e) => classify_error(&e),
            }
        }
        Ok(status) => classify_status(status),
        Err(e) => classify_error(&e),
    }
}

async fn request(client: &Client, method: Method, url: &Url) -> reqwest::Result<StatusCode> {
    client
        .request(method, url.clone())
        .send()
        .await
        .map(|r| r.status())
}

/// Servers that do not implement `HEAD` correctly often answer with these.
fn needs_get_fallback(status: StatusCode) -> bool {
    matches!(
        status.as_u16(),
        400 | 403 | 404 | 405 | 406 | 429 | 500 | 501 | 503
    )
}

/// Maps an HTTP status to an outcome.
#[must_use]
pub fn classify_status(status: StatusCode) -> ResourceOutcome {
    match status.as_u16() {
        200..=399 => ResourceOutcome::Valid,
        404 | 410 => ResourceOutcome::Invalid {
            reason: format!("HTTP {}", status.as_u16()),
        },
        401 | 403 => ResourceOutcome::PermissionDenied {
            status: status.as_u16(),
        },
        429 => ResourceOutcome::RateLimited,
        code => ResourceOutcome::Unreachable {
            reason: format!("HTTP {code}"),
        },
    }
}

fn classify_error(error: &reqwest::Error) -> ResourceOutcome {
    let mut source: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(e) = source {
        if e.is::<BlockedAddress>() {
            return ResourceOutcome::NotChecked {
                reason: "resolves to a private or loopback address".into(),
            };
        }
        if e.is::<TooManyRedirects>() {
            return ResourceOutcome::Unreachable {
                reason: "too many redirects".into(),
            };
        }
        source = e.source();
    }
    if error.is_timeout() {
        ResourceOutcome::Timeout
    } else if error.is_connect() {
        ResourceOutcome::Unreachable {
            reason: "connection failed".into(),
        }
    } else {
        ResourceOutcome::Unreachable {
            reason: error.to_string(),
        }
    }
}

fn literal_ip(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

/// Whether an address is publicly routable.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || a >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xff00) == 0xff00)
        }
    }
}

#[derive(Debug)]
struct BlockedAddress;

impl fmt::Display for BlockedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refusing to connect to a private or loopback address")
    }
}

impl StdError for BlockedAddress {}

#[derive(Debug)]
struct TooManyRedirects;

impl fmt::Display for TooManyRedirects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("too many redirects")
    }
}

impl StdError for TooManyRedirects {}

/// Resolves host names with the system resolver and drops non-public
/// addresses, so connections can only go to public hosts.
#[derive(Debug)]
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let public: Vec<SocketAddr> = addrs
                .iter()
                .copied()
                .filter(|a| is_public(a.ip()))
                .collect();
            if public.is_empty() && !addrs.is_empty() {
                return Err(Box::new(BlockedAddress) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    #[test]
    fn public_address_classification() {
        assert!(is_public(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
        for blocked in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "255.255.255.255",
        ] {
            assert!(!is_public(blocked.parse().expect("ip")), "{blocked}");
        }
        assert!(!is_public(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!is_public("fd00::1".parse().expect("ip")));
        assert!(!is_public("fe80::1".parse().expect("ip")));
        assert!(!is_public("::ffff:127.0.0.1".parse().expect("ip")));
        assert!(is_public("2606:4700::1111".parse().expect("ip")));
    }

    #[test]
    fn status_classification() {
        assert_eq!(classify_status(StatusCode::OK), ResourceOutcome::Valid);
        assert!(classify_status(StatusCode::NOT_FOUND).is_confirmed_broken());
        assert!(classify_status(StatusCode::GONE).is_confirmed_broken());
        assert_eq!(
            classify_status(StatusCode::FORBIDDEN),
            ResourceOutcome::PermissionDenied { status: 403 }
        );
        assert_eq!(
            classify_status(StatusCode::TOO_MANY_REQUESTS),
            ResourceOutcome::RateLimited
        );
        assert!(!classify_status(StatusCode::INTERNAL_SERVER_ERROR).is_confirmed_broken());
        assert!(!classify_status(StatusCode::BAD_REQUEST).is_confirmed_broken());
    }

    #[test]
    fn loopback_is_refused_without_network_access() {
        // No request is made: the literal address is rejected up front.
        let checker = HttpChecker::new(LinksConfig::default());
        let results = checker.check(&[
            "http://127.0.0.1:9/x".to_owned(),
            "http://[::1]/".to_owned(),
        ]);
        for url in ["http://127.0.0.1:9/x", "http://[::1]/"] {
            assert!(
                matches!(results.get(url), Some(ResourceOutcome::NotChecked { .. })),
                "{url}"
            );
        }
    }

    #[test]
    fn unsupported_and_malformed_urls() {
        let checker = HttpChecker::new(LinksConfig::default());
        let results = checker.check(&["ftp://example.org/x".to_owned(), "http://".to_owned()]);
        assert!(matches!(
            results.get("ftp://example.org/x"),
            Some(ResourceOutcome::NotChecked { .. })
        ));
        assert!(matches!(
            results.get("http://"),
            Some(ResourceOutcome::Invalid { .. })
        ));
    }
}
