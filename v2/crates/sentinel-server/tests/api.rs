//! HTTP tests for the API skeleton: error shape, request ids, OpenAPI and
//! the web UI. They need no database: the store points at a closed port.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sentinel_core::{Health, HealthState};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::Store;
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn state(web_dir: Option<std::path::PathBuf>) -> Result<AppState> {
    // Nothing listens on port 1: every query fails fast.
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(500))
        .connect_lazy("postgres://u:p@127.0.0.1:1/none")?;
    let store = Store::from_pool(pool);
    let keys = Arc::new(KeyRing::new(SecretKey::generate()?));
    let settings = Settings::new(store.clone(), keys);
    Ok(AppState {
        accounts: sentinel_server::accounts::Accounts::new(store.clone(), settings.clone()),
        settings,
        store,
        web_dir,
        trusted_proxies: sentinel_server::api::security::default_trusted_proxies().into(),
        checks: None,
        push: sentinel_server::push::PushIntake::default(),
        live: sentinel_server::live::Live::default(),
        snmp: sentinel_snmp::Snmp::default(),
        tools: sentinel_server::tools::Tools::default(),
    })
}

fn router() -> Result<Router> {
    Ok(app(state(None)?))
}

async fn send(app: Router, req: Request<Body>) -> Result<(StatusCode, axum::http::HeaderMap, Vec<u8>)> {
    let res = app.oneshot(req).await?;
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await?.to_bytes().to_vec();
    Ok((status, headers, body))
}

fn get(path: &str) -> Result<Request<Body>> {
    Ok(Request::get(path).body(Body::empty())?)
}

#[tokio::test]
async fn liveness_needs_no_database() -> Result<()> {
    let (status, _, body) = send(router()?, get("/health")?).await?;
    assert_eq!(status, StatusCode::OK);
    let h: Health = serde_json::from_slice(&body)?;
    assert_eq!(h.state, HealthState::Ok);
    Ok(())
}

#[tokio::test]
async fn api_health_reports_a_missing_database_as_degraded() -> Result<()> {
    let (status, _, body) = send(router()?, get("/api/v2/health")?).await?;
    assert_eq!(status, StatusCode::OK);
    let h: Health = serde_json::from_slice(&body)?;
    assert_eq!(h.state, HealthState::Degraded);
    Ok(())
}

#[tokio::test]
async fn unknown_api_routes_get_the_error_shape() -> Result<()> {
    let (status, headers, body) = send(router()?, get("/api/v2/no-such-thing")?).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    let v: Value = serde_json::from_slice(&body)?;
    assert_eq!(v["error"]["code"], "not_found");
    assert!(v["error"]["message"].as_str().is_some_and(|m| !m.is_empty()));
    let id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert_eq!(v["error"]["request_id"], id, "body and header carry the same id");
    Ok(())
}

#[tokio::test]
async fn wrong_method_gets_the_error_shape() -> Result<()> {
    let req = Request::delete("/api/v2/health").body(Body::empty())?;
    let (status, _, body) = send(router()?, req).await?;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let v: Value = serde_json::from_slice(&body)?;
    assert_eq!(v["error"]["code"], "method_not_allowed");
    Ok(())
}

#[tokio::test]
async fn request_ids_are_generated_or_kept_when_plain() -> Result<()> {
    let (_, h, _) = send(router()?, get("/health")?).await?;
    let generated = h
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert_eq!(generated.len(), 32, "{generated}");

    let req = Request::get("/health")
        .header("x-request-id", "proxy-0123456789")
        .body(Body::empty())?;
    let (_, h, _) = send(router()?, req).await?;
    assert_eq!(
        h.get("x-request-id").and_then(|v| v.to_str().ok()),
        Some("proxy-0123456789")
    );

    let req = Request::get("/health")
        .header("x-request-id", "bad id with spaces")
        .body(Body::empty())?;
    let (_, h, _) = send(router()?, req).await?;
    let replaced = h
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert_ne!(replaced, "bad id with spaces");
    assert_eq!(replaced.len(), 32);
    Ok(())
}

#[tokio::test]
async fn openapi_describes_the_api_and_every_documented_path_is_served() -> Result<()> {
    let (status, _, body) = send(router()?, get("/api/v2/openapi.json")?).await?;
    assert_eq!(status, StatusCode::OK);
    let doc: Value = serde_json::from_slice(&body)?;
    assert_eq!(doc["info"]["version"], sentinel_core::VERSION);
    assert!(doc["components"]["schemas"]["ErrorBody"].is_object(), "{doc}");
    let paths = doc["paths"].as_object().cloned().unwrap_or_default();
    assert!(paths.contains_key("/api/v2/health"));
    for (path, ops) in paths {
        assert!(path.starts_with("/api/v2/"), "{path}");
        for method in ops
            .as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let req = Request::builder()
                .method(method.to_uppercase().as_str())
                .uri(&path)
                .body(Body::empty())?;
            let (status, _, body) = send(router()?, req).await?;
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            assert!(
                // The router's own "no such endpoint", not a handler's
                // "no such thing" (such as an unknown push token).
                !(status == StatusCode::NOT_FOUND
                    && v["error"]["message"] == "There is no such API endpoint.")
                    && status != StatusCode::METHOD_NOT_ALLOWED,
                "{method} {path} is documented but not served"
            );
        }
    }
    Ok(())
}

/// A new endpoint needs a sign-in, or a line here and in the threat model.
#[tokio::test]
async fn everything_but_a_few_needs_a_sign_in() -> Result<()> {
    const OPEN: [&str; 23] = [
        "get /api/v2/health",
        "get /api/v2/setup",
        "post /api/v2/setup/account",
        "post /api/v2/setup/restore/uploads",
        "put /api/v2/setup/restore/uploads/{id}",
        "get /api/v2/setup/restore/uploads/{id}",
        "post /api/v2/setup/restore",
        "get /api/v2/auth/options",
        "post /api/v2/auth/sign-in",
        "post /api/v2/auth/sign-out",
        "post /api/v2/auth/passkey/sign-in/start",
        "post /api/v2/auth/passkey/sign-in/finish",
        "post /api/v2/auth/microsoft/sign-in",
        "post /api/v2/auth/microsoft/finish",
        "post /api/v2/auth/password-reset",
        "post /api/v2/auth/password-reset/check",
        "post /api/v2/auth/password-reset/finish",
        "post /api/v2/auth/invitation/check",
        "post /api/v2/auth/invitation/accept",
        "post /api/v2/acknowledge/check",
        "post /api/v2/acknowledge",
        "post /api/v2/push/{token}",
        // Signed by the agent instead.
        "post /api/v2/agent",
    ];
    // These two refuse the empty body first; the session comes after.
    const BODY_FIRST: [&str; 2] = [
        "post /api/v2/auth/mfa/passkey/finish",
        "post /api/v2/auth/passkeys/register/finish",
    ];
    let doc = serde_json::to_value(sentinel_server::api::openapi())?;
    let mut open = Vec::new();
    for (path, ops) in doc["paths"].as_object().into_iter().flatten() {
        for method in ops.as_object().into_iter().flat_map(|o| o.keys()) {
            let at: String = path
                .split('/')
                .map(|p| if p.starts_with('{') { "1" } else { p })
                .collect::<Vec<_>>()
                .join("/");
            let mut req = Request::builder().method(method.to_uppercase().as_str()).uri(at);
            if method != "get" {
                req = req.header(header::CONTENT_TYPE, "application/json");
            }
            let (status, ..) = send(router()?, req.body(Body::from("{}"))?).await?;
            if status != StatusCode::UNAUTHORIZED {
                open.push(format!("{method} {path}"));
            }
        }
    }
    let mut expected: Vec<String> = OPEN.iter().chain(&BODY_FIRST).map(|s| (*s).to_owned()).collect();
    expected.sort();
    open.sort();
    assert_eq!(open, expected);
    Ok(())
}

#[tokio::test]
async fn web_ui_serves_pages_assets_and_404s() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir(dir.path().join("assets"))?;
    std::fs::write(
        dir.path().join("index.html"),
        "<!doctype html><div id=root></div>",
    )?;
    std::fs::write(dir.path().join("assets/app-1a2b3c.js"), "console.log(1)")?;
    let app = || -> Result<Router> { Ok(app(state(Some(dir.path().to_path_buf()))?)) };

    // A client-side route gets index.html, never cached.
    let (status, h, body) = send(app()?, get("/hosts/42")?).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(body)?.contains("id=root"));
    assert_eq!(
        h.get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
        Some("no-cache")
    );

    // A hashed asset is cached for a year.
    let (status, h, _) = send(app()?, get("/assets/app-1a2b3c.js")?).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        h.get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("immutable"))
    );

    // A missing file is a 404, not the HTML page.
    let (status, _, _) = send(app()?, get("/assets/missing.js")?).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Path traversal stays inside the folder.
    let (status, _, _) = send(app()?, get("/assets/../../etc/passwd.txt")?).await?;
    assert_ne!(status, StatusCode::OK);

    // Only GET and HEAD.
    let (status, _, _) = send(app()?, Request::post("/hosts").body(Body::empty())?).await?;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    Ok(())
}

#[tokio::test]
async fn without_a_web_ui_pages_say_so() -> Result<()> {
    let (status, _, body) = send(router()?, get("/")?).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(String::from_utf8(body)?.contains("SENTINEL_WEB_DIR"));
    Ok(())
}

#[derive(serde::Deserialize)]
struct Probe {
    name: String,
}

/// A test-only router using the API's extractor and error type.
fn probe_router() -> Router {
    use axum::routing::post;
    use sentinel_server::api::{ApiError, ApiJson, MAX_BODY};
    Router::new()
        .route(
            "/probe",
            post(|ApiJson(p): ApiJson<Probe>| async move {
                if p.name == "boom" {
                    return Err(ApiError::internal("connection to 10.20.0.5 refused, password=x"));
                }
                Ok(p.name)
            }),
        )
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BODY))
        .layer(axum::middleware::from_fn(
            sentinel_server::api::request::middleware,
        ))
}

fn post_json(body: impl Into<Body>, content_type: Option<&str>) -> Result<Request<Body>> {
    let mut b = Request::post("/probe");
    if let Some(ct) = content_type {
        b = b.header(header::CONTENT_TYPE, ct);
    }
    Ok(b.body(body.into())?)
}

async fn error_code(req: Request<Body>) -> Result<(StatusCode, String)> {
    let (status, _, body) = send(probe_router(), req).await?;
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Ok((status, v["error"]["code"].as_str().unwrap_or("").to_owned()))
}

#[tokio::test]
async fn json_bodies_are_checked_and_errors_use_the_shape() -> Result<()> {
    let ok = send(
        probe_router(),
        post_json(r#"{"name":"core-sw-01"}"#, Some("application/json"))?,
    )
    .await?;
    assert_eq!(ok.0, StatusCode::OK);

    let cases = [
        (
            post_json(r#"{"name":"x"}"#, None)?,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
        ),
        (
            post_json("name=x", Some("application/x-www-form-urlencoded"))?,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
        ),
        (
            post_json("{not json", Some("application/json"))?,
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            post_json(r#"{"nom":"x"}"#, Some("application/json"))?,
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            post_json(
                format!(r#"{{"name":"{}"}}"#, "x".repeat(2 * 1024 * 1024)),
                Some("application/json"),
            )?,
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        ),
    ];
    for (req, status, code) in cases {
        assert_eq!(error_code(req).await?, (status, code.to_owned()));
    }
    Ok(())
}

#[tokio::test]
async fn internal_errors_never_reach_the_client() -> Result<()> {
    let req = post_json(r#"{"name":"boom"}"#, Some("application/json"))?;
    let (status, _, body) = send(probe_router(), req).await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let text = String::from_utf8(body)?;
    assert!(
        !text.contains("10.20.0.5") && !text.contains("password"),
        "{text}"
    );
    let v: Value = serde_json::from_str(&text)?;
    assert_eq!(v["error"]["code"], "internal");
    assert!(v["error"]["request_id"].is_string());
    Ok(())
}
