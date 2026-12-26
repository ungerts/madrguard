//! Messages for operators, one line each on standard error.
//!
//! Neither tokens nor documents may appear here.

use std::time::Duration;

use axum::http::{Method, StatusCode};

/// The client a token was issued to, attached to the response for the log.
#[derive(Debug, Clone)]
pub(crate) struct ClientId(pub(crate) String);

/// Logs an event.
pub(crate) fn event(message: &str) {
    eprintln!("madrguard: {}", printable(message));
}

/// Logs a completed request.
pub(crate) fn request(
    method: &Method,
    path: &str,
    status: StatusCode,
    duration: Duration,
    flow_id: &str,
    client: Option<&ClientId>,
) {
    let client = client.map_or("-", |c| &c.0);
    event(&format!(
        "method={method} path={path} status={} duration_ms={} flow_id={flow_id} client={client:?}",
        status.as_u16(),
        duration.as_millis(),
    ));
}

/// Escapes control characters, so that values cannot fake further lines.
fn printable(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let escaped = c.is_control().then(|| c.escape_default());
            let plain = escaped.is_none().then_some(c);
            escaped.into_iter().flatten().chain(plain)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_stay_on_one_line() {
        assert_eq!(printable("ä\nb\u{1b}[0m"), "ä\\nb\\u{1b}[0m");
    }
}
