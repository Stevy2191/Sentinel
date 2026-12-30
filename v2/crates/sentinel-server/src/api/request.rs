//! Request ids and request logging.
//!
//! Every request gets an id: the incoming `x-request-id` header when a
//! trusted proxy set a well-formed one, otherwise a new random one. The id
//! is in the response's `x-request-id` header, in every error body, and on
//! every log line written while handling the request, so one id finds a
//! problem in the logs.
//!
//! The log line for a request has the client address (after trusted-proxy
//! handling), the method, the path **without** the query string (queries
//! can hold tokens), the status and the time taken. Push URLs carry their
//! token in the path, so that part is logged as `…` (see [`log_path`]).

use std::time::Instant;

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

/// The request id header.
pub const HEADER: &str = "x-request-id";

tokio::task_local! {
    static REQUEST_ID: String;
}

/// The id of the request being handled, if any.
pub fn current_request_id() -> Option<String> {
    REQUEST_ID.try_with(Clone::clone).ok()
}

/// Runs something as a part of the request with this id, for work that goes
/// on in a task of its own.
pub fn with_id<F: std::future::Future>(
    id: Option<String>,
    work: F,
) -> impl std::future::Future<Output = F::Output> {
    REQUEST_ID.scope(id.unwrap_or_else(new_id), work)
}

/// The request's id, as an extension, for handlers that want it.
#[derive(Debug, Clone)]
pub struct RequestId(pub String);

/// Accepts an incoming id only if it is short and plain (letters, digits,
/// `-`, `_`, `.`), so a client cannot inject text into the logs.
fn valid(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// A new random id: 16 random bytes as 32 hex characters.
fn new_id() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // Extremely unlikely; ids are for correlation, not security.
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        b = n.to_be_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Middleware: assigns the id, logs the request, sets the response header.
pub async fn middleware(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid(v))
        .map_or_else(new_id, str::to_owned);
    req.extensions_mut().insert(RequestId(id.clone()));

    let method = req.method().clone();
    let path = log_path(req.uri().path());
    let client = req
        .extensions()
        .get::<super::security::ClientInfo>()
        .and_then(|c| c.ip)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    let span = tracing::info_span!("request", request_id = %id, %client, %method, %path);
    let started = Instant::now();

    let mut res = REQUEST_ID
        .scope(id.clone(), next.run(req).instrument(span.clone()))
        .await;

    let status = res.status();
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    span.in_scope(|| {
        if status.is_server_error() {
            tracing::warn!(status = status.as_u16(), ms, "request failed");
        } else {
            tracing::info!(status = status.as_u16(), ms, "request");
        }
    });
    if let Ok(v) = HeaderValue::from_str(&id) {
        res.headers_mut().insert(HEADER, v);
    }
    res
}

/// The path as logged: a push URL's token (`/api/v2/push/{token}`) is a
/// credential, so it is replaced with `…`.
fn log_path(path: &str) -> String {
    const PUSH: &str = "/api/v2/push/";
    match path.strip_prefix(PUSH) {
        Some(rest) if !rest.is_empty() => {
            let tail = rest.find('/').map_or("", |i| &rest[i..]);
            format!("{PUSH}\u{2026}{tail}")
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_tokens_stay_out_of_the_log() {
        assert_eq!(log_path("/api/v2/push/AbC123secret"), "/api/v2/push/\u{2026}");
        assert_eq!(log_path("/api/v2/push/AbC123secret/x"), "/api/v2/push/\u{2026}/x");
        assert_eq!(log_path("/api/v2/push/"), "/api/v2/push/");
        assert_eq!(log_path("/api/v2/hosts/7"), "/api/v2/hosts/7");
    }

    #[test]
    fn only_plain_incoming_ids_are_kept() {
        assert!(valid("0123456789abcdef"));
        assert!(valid("proxy-req_1.2-abcdef"));
        assert!(!valid("short"));
        assert!(!valid(&"a".repeat(65)));
        assert!(!valid("abc def ghijkl"));
        assert!(!valid("abcdefgh\nlevel=error fake"));
        assert!(!valid("abcdefgh\u{e9}"));
    }

    #[test]
    fn new_ids_are_unique_hex() {
        let a = new_id();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, new_id());
    }
}
