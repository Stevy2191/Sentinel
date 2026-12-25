//! HTTP tests for task A5: security headers, HSTS behind a trusted proxy,
//! and the cross-site request (CSRF) defense. Only the last test needs a
//! database (it skips without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use sentinel_server::api::security::{API_CSP, UI_CSP, default_trusted_proxies};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::Store;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn state_with(store: Store) -> Result<AppState> {
    let keys = Arc::new(KeyRing::new(SecretKey::generate()?));
    let settings = Settings::new(store.clone(), keys);
    Ok(AppState {
        accounts: sentinel_server::accounts::Accounts::new(store.clone(), settings.clone()),
        settings,
        store,
        web_dir: None,
        trusted_proxies: default_trusted_proxies().into(),
        checks: None,
        push: sentinel_server::push::PushIntake::default(),
        live: sentinel_server::live::Live::default(),
        snmp: sentinel_snmp::Snmp::default(),
        tools: sentinel_server::tools::Tools::default(),
    })
}

fn state() -> Result<AppState> {
    // Nothing listens on port 1: every query fails fast.
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://u:p@127.0.0.1:1/none")?;
    state_with(Store::from_pool(pool))
}

/// A request arriving from `peer`.
fn from(peer: &str, mut req: Request<Body>) -> Result<Request<Body>> {
    let addr: SocketAddr = peer.parse()?;
    req.extensions_mut().insert(ConnectInfo(addr));
    Ok(req)
}

async fn send(state: AppState, req: Request<Body>) -> Result<(StatusCode, HeaderMap, Value)> {
    let res = app(state).oneshot(req).await?;
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await?.to_bytes();
    let v = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Ok((status, headers, v))
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

/// A POST to an API path that exists for GET only: when the CSRF defense
/// lets it through, the router answers 405.
fn post(headers: &[(&str, &str)], body: &str) -> Result<Request<Body>> {
    let mut b = Request::post("/api/v2/health").header(header::HOST, "monitor.example.org");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    from("192.0.2.10:50000", b.body(Body::from(body.to_owned()))?)
}

#[tokio::test]
async fn every_response_carries_the_security_headers() -> Result<()> {
    for (path, csp) in [
        ("/api/v2/health", API_CSP),
        ("/hosts", UI_CSP),
        ("/health", UI_CSP),
    ] {
        let req = from("192.0.2.10:50000", Request::get(path).body(Body::empty())?)?;
        let (_, h, _) = send(state()?, req).await?;
        assert_eq!(h["content-security-policy"], csp, "{path}");
        assert_eq!(h["x-content-type-options"], "nosniff");
        assert_eq!(h["x-frame-options"], "DENY");
        assert_eq!(h["referrer-policy"], "same-origin");
        assert!(h.contains_key("permissions-policy"));
        assert!(
            !h.contains_key("strict-transport-security"),
            "no HSTS over plain HTTP"
        );
        if path.starts_with("/api/") {
            assert_eq!(h[header::CACHE_CONTROL], "no-store");
        }
    }
    Ok(())
}

#[tokio::test]
async fn hsts_only_when_a_trusted_proxy_says_https() -> Result<()> {
    let req = |peer: &str| -> Result<Request<Body>> {
        from(
            peer,
            Request::get("/api/v2/health")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())?,
        )
    };
    let (_, h, _) = send(state()?, req("127.0.0.1:40000")?).await?;
    assert_eq!(h["strict-transport-security"], "max-age=31536000");
    let (_, h, _) = send(state()?, req("192.0.2.10:40000")?).await?;
    assert!(!h.contains_key("strict-transport-security"));
    Ok(())
}

#[tokio::test]
async fn mutations_from_another_site_are_refused() -> Result<()> {
    let json_ct = ("content-type", "application/json");
    let refused = [
        post(&[("origin", "https://evil.example.org"), json_ct], "{}")?,
        post(&[("origin", "null"), json_ct], "{}")?,
        // A sibling host is another site for this purpose.
        post(&[("origin", "http://other.example.org"), json_ct], "{}")?,
        post(&[("sec-fetch-site", "cross-site"), json_ct], "{}")?,
        post(&[("sec-fetch-site", "same-site"), json_ct], "{}")?,
    ];
    for req in refused {
        let (status, _, v) = send(state()?, req).await?;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(code(&v), "cross_site_request");
    }

    // A form post from a page that hides its origin is still refused:
    // forms cannot send JSON.
    let (status, _, v) = send(
        state()?,
        post(&[("content-type", "application/x-www-form-urlencoded")], "a=b")?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(code(&v), "unsupported_media_type");
    let (status, _, _) = send(state()?, post(&[("content-type", "text/plain")], "{}")?).await?;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    Ok(())
}

#[tokio::test]
async fn same_site_pages_and_scripts_get_through() -> Result<()> {
    let json_ct = ("content-type", "application/json");
    let allowed = [
        post(&[("origin", "http://monitor.example.org"), json_ct], "{}")?,
        post(&[("origin", "http://Monitor.example.org:80"), json_ct], "{}")?,
        post(&[("sec-fetch-site", "same-origin"), json_ct], "{}")?,
        // A script with no Origin and no Sec-Fetch-Site (an API client).
        post(&[json_ct], "{}")?,
        // No body at all.
        post(&[("origin", "http://monitor.example.org")], "")?,
    ];
    for req in allowed {
        let (status, _, v) = send(state()?, req).await?;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{v}");
    }

    // Behind a trusted proxy, the public address is the one that counts.
    let req = Request::post("/api/v2/health")
        .header(header::HOST, "127.0.0.1:3101")
        .header("x-forwarded-host", "monitor.example.org")
        .header("x-forwarded-proto", "https")
        .header("origin", "https://monitor.example.org")
        .header("content-type", "application/json")
        .body(Body::from("{}"))?;
    let (status, _, _) = send(state()?, from("127.0.0.1:40000", req)?).await?;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    // A stranger claiming to be a proxy is not believed.
    let req = Request::post("/api/v2/health")
        .header(header::HOST, "10.20.0.5:3101")
        .header("x-forwarded-host", "evil.example.org")
        .header("origin", "http://evil.example.org")
        .header("content-type", "application/json")
        .body(Body::from("{}"))?;
    let (status, _, _) = send(state()?, from("192.0.2.10:40000", req)?).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn the_external_url_setting_is_an_allowed_origin() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state_with(db.store.clone())?;
    let def = SettingDef::find("general.external_url").expect("registered");
    let req = || {
        post(
            &[
                ("origin", "https://sentinel.example.org"),
                ("content-type", "application/json"),
            ],
            "{}",
        )
    };

    let (status, _, _) = send(state.clone(), req()?).await?;
    assert_eq!(status, StatusCode::FORBIDDEN, "not yet configured");

    state
        .settings
        .set(
            def,
            &json!("https://sentinel.example.org/"),
            &Actor::user(1, "admin"),
            &Origin::default(),
        )
        .await?;
    let (status, _, _) = send(state.clone(), req()?).await?;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    db.drop_db().await?;
    Ok(())
}
