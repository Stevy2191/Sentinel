//! Request security: who the client really is, security headers on every
//! response, and the cross-site request (CSRF) defense.
//!
//! - **Client address.** `X-Forwarded-For`, `X-Forwarded-Proto` and
//!   `X-Forwarded-Host` are believed only when the connection comes from a
//!   trusted proxy (`SENTINEL_TRUSTED_PROXIES`, default: this machine
//!   only). Anyone else could write anything there.
//! - **Headers.** CSP, frame denial, `nosniff`, referrer and permissions
//!   policies on everything; `no-store` on the API; HSTS when the request
//!   came over HTTPS.
//! - **CSRF.** Every request that can change something (not GET, HEAD or
//!   OPTIONS) must come from Sentinel's own pages: a browser's `Origin` must
//!   match the address Sentinel was reached at (or the external URL
//!   setting), and a body must be JSON, which a page on another site cannot
//!   send without Sentinel's permission (no CORS is offered).
//!
//! Developer notes: `v2/docs/dev/security.md`.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use ipnet::IpNet;

use super::{ApiError, AppState};
use crate::settings::SettingDef;

/// What we know about the client, after trusted-proxy handling. Added to
/// every request's extensions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientInfo {
    /// The client's address: the connection's peer, or, behind a trusted
    /// proxy, the nearest untrusted address in `X-Forwarded-For`.
    pub ip: Option<IpAddr>,
    /// Whether the client reached Sentinel over HTTPS.
    pub https: bool,
    /// The host the client asked for (`Host`, or `X-Forwarded-Host` from a
    /// trusted proxy), lowercase.
    pub host: Option<String>,
}

impl ClientInfo {
    /// Where this request came from, for the audit log: the client address
    /// and the current request id.
    pub fn audit_origin(&self) -> sentinel_store::audit::Origin {
        sentinel_store::audit::Origin {
            ip: self.ip,
            request_id: super::request::current_request_id(),
        }
    }
}

/// The proxies whose forwarding headers are believed.
pub fn default_trusted_proxies() -> Vec<IpNet> {
    ["127.0.0.0/8", "::1/128"]
        .iter()
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn is_trusted(ip: IpAddr, trusted: &[IpNet]) -> bool {
    let ip = canonical(ip);
    trusted.iter().any(|n| n.contains(&ip))
}

/// IPv4 addresses arriving as IPv6-mapped (`::ffff:10.20.0.5`) are treated
/// as IPv4, so `10.20.0.0/16` matches them.
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    }
}

fn header_str<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Works out the client from the peer address and, only for trusted peers,
/// the forwarding headers.
pub fn client_info(peer: Option<IpAddr>, headers: &HeaderMap, trusted: &[IpNet]) -> ClientInfo {
    let host_header = header_str(headers, &header::HOST).map(str::to_ascii_lowercase);
    let Some(peer) = peer.map(canonical) else {
        return ClientInfo {
            ip: None,
            https: false,
            host: host_header,
        };
    };
    if !is_trusted(peer, trusted) {
        return ClientInfo {
            ip: Some(peer),
            https: false,
            host: host_header,
        };
    }
    // Walk X-Forwarded-For from the right (nearest hop) and stop at the
    // first address that is not one of our proxies. Anything unparsable
    // means we cannot tell, so we fall back to the peer.
    let mut ip = peer;
    let xff_name = HeaderName::from_static("x-forwarded-for");
    let hops: Vec<&str> = headers
        .get_all(&xff_name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    for hop in hops.iter().rev() {
        match hop.parse::<IpAddr>() {
            Ok(addr) => {
                ip = canonical(addr);
                if !is_trusted(ip, trusted) {
                    break;
                }
            }
            Err(_) => {
                ip = peer;
                break;
            }
        }
    }
    let last = |name: &'static str| {
        header_str(headers, &HeaderName::from_static(name))
            .and_then(|v| v.rsplit(',').next())
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
    };
    ClientInfo {
        ip: Some(ip),
        https: last("x-forwarded-proto").as_deref() == Some("https"),
        host: last("x-forwarded-host").or(host_header),
    }
}

/// Middleware (outermost): records [`ClientInfo`] on the request.
pub async fn client_info_layer(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let info = client_info(peer, req.headers(), &state.trusted_proxies);
    req.extensions_mut().insert(info);
    next.run(req).await
}

/// The Content-Security-Policy for the web UI: only Sentinel's own files,
/// no inline scripts or styles, no framing, no plugins.
pub const UI_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; \
base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// [`UI_CSP`], with pictures from one more server: that of the geographic
/// map's background.
pub fn ui_csp_with_pictures_from(origin: &str) -> String {
    UI_CSP.replace("img-src 'self' data:", &format!("img-src 'self' data: {origin}"))
}

/// The Content-Security-Policy for API answers: nothing may load.
pub const API_CSP: &str = "default-src 'none'; frame-ancestors 'none'";

/// Middleware: security headers on every response.
pub async fn headers_layer(req: Request, next: Next) -> Response {
    let https = req.extensions().get::<ClientInfo>().is_some_and(|c| c.https);
    let api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut HeaderMap, name: &'static str, value: &'static str| {
        h.insert(HeaderName::from_static(name), HeaderValue::from_static(value));
    };
    // The page itself may already have one that lets the maps load their
    // background.
    if !h.contains_key(header::CONTENT_SECURITY_POLICY) {
        set(h, "content-security-policy", if api { API_CSP } else { UI_CSP });
    }
    set(h, "x-content-type-options", "nosniff");
    set(h, "x-frame-options", "DENY");
    set(h, "referrer-policy", "same-origin");
    set(h, "cross-origin-opener-policy", "same-origin");
    set(h, "cross-origin-resource-policy", "same-origin");
    set(
        h,
        "permissions-policy",
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
    );
    if api {
        set(h, "cache-control", "no-store");
    }
    if https {
        set(h, "strict-transport-security", "max-age=31536000");
    }
    res
}

/// Whether `method` can change something.
fn is_mutation(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// `scheme://host[:port]`, lowercase, default port dropped; `None` if the
/// text is not an origin.
pub fn normalize_origin(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase();
    let (scheme, rest) = text.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let authority = match (scheme, authority.rsplit_once(':')) {
        ("https", Some((h, "443"))) | ("http", Some((h, "80"))) => h,
        _ => authority,
    };
    Some(format!("{scheme}://{authority}"))
}

/// The origins a mutation may come from: the address the client used, and
/// the external URL setting.
async fn allowed_origins(state: &AppState, info: Option<&ClientInfo>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(host) = info.and_then(|i| i.host.as_deref()) {
        let scheme = if info.is_some_and(|i| i.https) {
            "https"
        } else {
            "http"
        };
        out.extend(normalize_origin(&format!("{scheme}://{host}")));
    }
    if let Some(def) = SettingDef::find("general.external_url") {
        // A database hiccup must not open the door; it only narrows it.
        if let Ok(v) = state.settings.get(def).await {
            out.extend(v.as_str().and_then(normalize_origin));
        }
    }
    out
}

/// Whether the request carries a body. HTTP/2 bodies need not have a
/// `Content-Length`, so "no body" means an empty or finished stream.
fn has_body(req: &Request) -> bool {
    use axum::body::HttpBody;
    let empty_by_header = header_str(req.headers(), &header::CONTENT_LENGTH)
        .and_then(|v| v.trim().parse::<u64>().ok())
        == Some(0);
    !(empty_by_header || req.body().is_end_stream() || req.body().size_hint().exact() == Some(0))
}

fn is_json(headers: &HeaderMap) -> bool {
    header_str(headers, &header::CONTENT_TYPE)
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

/// Middleware: the CSRF defense for every mutation.
pub async fn csrf_layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !is_mutation(req.method()) {
        return next.run(req).await;
    }
    let headers = req.headers();
    if let Some(origin) = header_str(headers, &header::ORIGIN) {
        let allowed = allowed_origins(&state, req.extensions().get::<ClientInfo>()).await;
        let ok = normalize_origin(origin).is_some_and(|o| allowed.contains(&o));
        if !ok {
            tracing::warn!(origin, "refused a request from another site");
            return ApiError::CrossSite.into_response();
        }
    } else if let Some(site) = header_str(headers, &HeaderName::from_static("sec-fetch-site")) {
        // Browsers that send no Origin still say where the request came from.
        if !matches!(site, "same-origin" | "none") {
            tracing::warn!(site, "refused a request from another site");
            return ApiError::CrossSite.into_response();
        }
    }
    // No Origin and no Sec-Fetch-Site: not a browser (a script with an API
    // token), which CSRF cannot affect.
    // A page of another site cannot send this type either without asking.
    let is_upload = ["/api/v2/backups/uploads/", "/api/v2/setup/restore/uploads/"]
        .iter()
        .any(|p| req.uri().path().starts_with(p))
        && header_str(req.headers(), &header::CONTENT_TYPE) == Some("application/octet-stream");
    // What agents send is signed, and not by a browser.
    let is_agent = req.uri().path() == super::agent::PATH
        && header_str(req.headers(), &header::CONTENT_TYPE) == Some(super::agent::FRAME);
    // OAuth sends this one as a form. It counts no cookie.
    let is_token = req.uri().path() == super::oauth::TOKEN;
    if has_body(&req) && !is_json(req.headers()) && !is_upload && !is_agent && !is_token {
        return ApiError::UnsupportedMediaType.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdrs(list: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in list {
            h.append(
                HeaderName::from_static(k),
                HeaderValue::from_str(v).expect("ascii"),
            );
        }
        h
    }

    fn ip(s: &str) -> Option<IpAddr> {
        s.parse().ok()
    }

    fn nets(list: &[&str]) -> Vec<IpNet> {
        list.iter().filter_map(|n| n.parse().ok()).collect()
    }

    #[test]
    fn forwarding_headers_from_strangers_are_ignored() {
        let h = hdrs(&[
            ("x-forwarded-for", "10.20.0.66"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "evil.example.org"),
            ("host", "monitor.example.org"),
        ]);
        let c = client_info(ip("192.0.2.10"), &h, &default_trusted_proxies());
        assert_eq!(c.ip, ip("192.0.2.10"));
        assert!(!c.https);
        assert_eq!(c.host.as_deref(), Some("monitor.example.org"));
    }

    #[test]
    fn a_trusted_proxy_is_believed_up_to_the_first_untrusted_hop() {
        let trusted = nets(&["10.20.9.0/24", "127.0.0.1/32"]);
        // A client spoofs a hop; the proxy appends the real client.
        let h = hdrs(&[
            ("x-forwarded-for", "203.0.113.7, 10.20.1.50, 10.20.9.2"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "Monitor.Example.org"),
        ]);
        let c = client_info(ip("10.20.9.1"), &h, &trusted);
        assert_eq!(
            c.ip,
            ip("10.20.1.50"),
            "nearest untrusted hop, not the spoofed one"
        );
        assert!(c.https);
        assert_eq!(c.host.as_deref(), Some("monitor.example.org"));

        let bad = hdrs(&[("x-forwarded-for", "not-an-ip, 10.20.1.50")]);
        assert_eq!(client_info(ip("10.20.9.1"), &bad, &trusted).ip, ip("10.20.1.50"));
        let bad = hdrs(&[("x-forwarded-for", "10.20.1.50, garbage")]);
        assert_eq!(client_info(ip("10.20.9.1"), &bad, &trusted).ip, ip("10.20.9.1"));
    }

    #[test]
    fn ipv4_mapped_peers_match_ipv4_ranges() {
        let c = client_info(
            ip("::ffff:127.0.0.1"),
            &hdrs(&[("x-forwarded-for", "10.20.1.5")]),
            &default_trusted_proxies(),
        );
        assert_eq!(c.ip, ip("10.20.1.5"));
    }

    #[test]
    fn origins_are_normalized() {
        assert_eq!(
            normalize_origin("HTTPS://Monitor.example.org:443"),
            Some("https://monitor.example.org".into())
        );
        assert_eq!(
            normalize_origin("http://10.20.0.5:80/x"),
            Some("http://10.20.0.5".into())
        );
        assert_eq!(
            normalize_origin("http://10.20.0.5:3101"),
            Some("http://10.20.0.5:3101".into())
        );
        assert_eq!(
            normalize_origin("https://[::1]:443"),
            Some("https://[::1]".into())
        );
        assert_eq!(
            normalize_origin("https://[::1]:8443"),
            Some("https://[::1]:8443".into())
        );
        assert_eq!(normalize_origin("null"), None);
        assert_eq!(normalize_origin("file:///etc"), None);
        assert_eq!(normalize_origin("https://user@evil.example.org"), None);
    }
}
