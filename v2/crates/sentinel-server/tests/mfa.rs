//! HTTP tests for multi-factor sign-in (task B3), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::totp::{code_at, now_unix, step_of};
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

fn state(db: &TestDb) -> Result<AppState> {
    let store = db.store.clone();
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    let accounts = Accounts::with(
        store.clone(),
        settings.clone(),
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    );
    Ok(AppState {
        store,
        settings,
        accounts,
        web_dir: None,
        trusted_proxies: default_trusted_proxies().into(),
        checks: None,
        push: sentinel_server::push::PushIntake::default(),
        live: sentinel_server::live::Live::default(),
        snmp: sentinel_snmp::Snmp::default(),
        tools: sentinel_server::tools::Tools::default(),
    })
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Reply {
    fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }
    fn field(&self, name: &str) -> &str {
        self.body["error"]["fields"][name].as_str().unwrap_or("")
    }
    fn cookie(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| !v.contains("Max-Age=0"))
            .and_then(|v| v.split(';').next())
            .map(str::to_owned)
    }
}

async fn call(router: Router, req: Request<Body>) -> Result<Reply> {
    let mut req = req;
    let addr: SocketAddr = "10.20.1.50:40000".parse()?;
    req.extensions_mut().insert(ConnectInfo(addr));
    let res = router.oneshot(req).await?;
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await?.to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok(Reply {
        status,
        headers,
        body,
    })
}

fn request(method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> Result<Request<Body>> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "monitor.example.org");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    Ok(match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))?,
        None => b.body(Body::empty())?,
    })
}

async fn api(
    state: &AppState,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Result<Reply> {
    call(app(state.clone()), request(method, path, cookie, body)?).await
}

async fn sign_in(state: &AppState) -> Result<(Reply, String)> {
    let r = api(
        state,
        "POST",
        "/api/v2/auth/sign-in",
        None,
        Some(json!({"username": "noc", "password": PASSWORD})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let cookie = r.cookie().ok_or_else(|| anyhow!("no cookie"))?;
    Ok((r, cookie))
}

fn base32_decode(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = alphabet.iter().position(|&a| a == c).unwrap_or(0);
        buffer = (buffer << 5) | u32::try_from(v).unwrap_or(0);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).unwrap_or(0));
        }
    }
    out
}

fn code(secret: &[u8], step_offset: u64) -> String {
    format!("{:06}", code_at(secret, step_of(now_unix()) + step_offset))
}

/// Signs in and sets up the authenticator. Returns the secret, the
/// recovery codes and the full session cookie.
async fn enroll(state: &AppState) -> Result<(Vec<u8>, Vec<String>, String)> {
    let (r, pending) = sign_in(state).await?;
    assert_eq!(r.body["next"], "mfa_setup");
    let setup = api(
        state,
        "POST",
        "/api/v2/auth/mfa/authenticator",
        Some(&pending),
        None,
    )
    .await?;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let secret_b32 = setup.body["secret"].as_str().unwrap_or_default().to_owned();
    let uri = setup.body["otpauth_uri"].as_str().unwrap_or_default();
    assert!(
        uri.starts_with("otpauth://totp/Sentinel:noc?secret=") && uri.contains(&secret_b32),
        "{uri}"
    );
    let secret = base32_decode(&secret_b32);
    assert_eq!(secret.len(), 20);

    let wrong = api(
        state,
        "POST",
        "/api/v2/auth/mfa/authenticator/confirm",
        Some(&pending),
        Some(json!({"code": "000000"})),
    )
    .await?;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    let ok = api(
        state,
        "POST",
        "/api/v2/auth/mfa/authenticator/confirm",
        Some(&pending),
        Some(json!({"code": code(&secret, 0)})),
    )
    .await?;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    let codes: Vec<String> = ok.body["recovery_codes"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let full = ok.cookie().ok_or_else(|| anyhow!("no cookie"))?;
    // The pending cookie is replaced, not upgraded.
    let old = api(state, "GET", "/api/v2/auth/me", Some(&pending), None).await?;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    Ok((secret, codes, full))
}

async fn setup(db: &TestDb) -> Result<AppState> {
    let state = state(db)?;
    let pw = SecretString::from(PASSWORD);
    state
        .accounts
        .create_local(
            &NewAccount {
                username: "noc",
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok(state)
}

#[tokio::test]
async fn first_sign_in_sets_up_an_authenticator() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;

    // Before the second step the session opens nothing but MFA.
    let (_, pending) = sign_in(&state).await?;
    for path in ["/api/v2/auth/me", "/api/v2/auth/mfa"] {
        let r = api(&state, "GET", path, Some(&pending), None).await?;
        assert_eq!(
            (r.status, r.code()),
            (StatusCode::UNAUTHORIZED, "mfa_required"),
            "{path}"
        );
    }
    let r = api(
        &state,
        "POST",
        "/api/v2/auth/sign-out-everywhere",
        Some(&pending),
        None,
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/verify",
        Some(&pending),
        Some(json!({"code": "123456"})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "no authenticator yet");

    let (_, codes, full) = enroll(&state).await?;
    assert_eq!(codes.len(), 10);
    let me = api(&state, "GET", "/api/v2/auth/me", Some(&full), None).await?;
    assert_eq!(me.status, StatusCode::OK);
    let status = api(&state, "GET", "/api/v2/auth/mfa", Some(&full), None).await?;
    assert_eq!(
        status.body,
        json!({"authenticator": true, "passkeys": 0, "recovery_codes_left": 10, "required": true})
    );

    // A second setup is refused once one is confirmed.
    let (r, pending) = sign_in(&state).await?;
    assert_eq!(r.body["next"], "mfa");
    let again = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/authenticator",
        Some(&pending),
        None,
    )
    .await?;
    assert_eq!(again.status, StatusCode::CONFLICT);

    // The secret is sealed with the server key, never stored plain.
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT secret_sealed FROM mfa_totp")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(sealed[0], 1, "sealed format version");
    let stored_codes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mfa_recovery_codes WHERE length(code_hash) = 32")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(stored_codes, 10);
    let enrolled: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'auth.mfa_enrolled'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(enrolled, 1);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn codes_work_once_and_recovery_codes_too() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let (secret, codes, _) = enroll(&state).await?;

    // The code used for setup cannot be used again (replay).
    let (_, pending) = sign_in(&state).await?;
    let verify = |cookie: String, body: Value| {
        let state = state.clone();
        async move {
            api(
                &state,
                "POST",
                "/api/v2/auth/mfa/verify",
                Some(&cookie),
                Some(body),
            )
            .await
        }
    };
    // Read which one it was: by now the clock may have moved on to a new code.
    let used: i64 = sqlx::query_scalar("SELECT last_used_step FROM mfa_totp")
        .fetch_one(db.store.pool())
        .await?;
    let used = format!("{:06}", code_at(&secret, u64::try_from(used)?));
    let replay = verify(pending.clone(), json!({"code": used})).await?;
    assert_eq!(replay.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(replay.field("code").contains("already used"), "{}", replay.body);

    // A newer code works, once.
    let next = code(&secret, 1);
    let ok = verify(pending.clone(), json!({"code": next})).await?;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    let full = ok.cookie().unwrap_or_default();
    assert_eq!(
        api(&state, "GET", "/api/v2/auth/me", Some(&full), None)
            .await?
            .status,
        StatusCode::OK
    );
    let (_, pending) = sign_in(&state).await?;
    let again = verify(pending.clone(), json!({"code": next})).await?;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A recovery code, typed carelessly, works once.
    let careless = codes[3].to_uppercase().replace('-', " ");
    let ok = verify(pending.clone(), json!({"recovery_code": careless})).await?;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    let (_, pending) = sign_in(&state).await?;
    let reused = verify(pending.clone(), json!({"recovery_code": codes[3]})).await?;
    assert_eq!(reused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let both = verify(pending, json!({"code": "123456", "recovery_code": codes[4]})).await?;
    assert_eq!(both.status, StatusCode::UNPROCESSABLE_ENTITY);

    let full = ok.cookie().unwrap_or_default();
    let status = api(&state, "GET", "/api/v2/auth/mfa", Some(&full), None).await?;
    assert_eq!(status.body["recovery_codes_left"], 9);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn five_wrong_codes_lock_the_account() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let (secret, _, _) = enroll(&state).await?;
    let (_, pending) = sign_in(&state).await?;
    for _ in 0..5 {
        let r = api(
            &state,
            "POST",
            "/api/v2/auth/mfa/verify",
            Some(&pending),
            Some(json!({"code": "000000"})),
        )
        .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // Locked: even the right code is refused and the pending session ends.
    let r = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/verify",
        Some(&pending),
        Some(json!({"code": code(&secret, 1)})),
    )
    .await?;
    assert!(r.field("code").contains("15 minutes"), "{}", r.body);
    let r = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/verify",
        Some(&pending),
        Some(json!({"code": "1"})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // The password step is locked too.
    let r = api(
        &state,
        "POST",
        "/api/v2/auth/sign-in",
        None,
        Some(json!({"username": "noc", "password": PASSWORD})),
    )
    .await?;
    assert_eq!(r.code(), "invalid_credentials");
    let lockouts: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'auth.lockout'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(lockouts, 1);
    db.drop_db().await?;
    Ok(())
}

/// Someone who knows the password must not get fresh tries at the second
/// step by entering it again.
#[tokio::test]
async fn the_password_does_not_forgive_wrong_codes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let (secret, _, _) = enroll(&state).await?;
    let verify = async |pending: &str, code: String| {
        let body = json!({ "code": code });
        api(
            &state,
            "POST",
            "/api/v2/auth/mfa/verify",
            Some(pending),
            Some(body),
        )
        .await
    };
    for _ in 0..4 {
        let (_, pending) = sign_in(&state).await?;
        verify(&pending, "000000".to_owned()).await?;
    }
    let (_, pending) = sign_in(&state).await?;
    let r = verify(&pending, "000000".to_owned()).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = verify(&pending, code(&secret, 1)).await?;
    assert!(r.field("code").contains("15 minutes"), "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

/// Tries sent at once count one after the other, and a password that was
/// already on its way when the account was locked does not open it again.
#[tokio::test]
async fn tries_at_the_same_time_do_not_get_past_the_lock() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    enroll(&state).await?;
    let (_, pending) = sign_in(&state).await?;
    let tries = (0..20).map(|_| {
        api(
            &state,
            "POST",
            "/api/v2/auth/mfa/verify",
            Some(&pending),
            Some(json!({"code": "000000"})),
        )
    });
    for r in futures_util::future::join_all(tries).await {
        assert_ne!(r?.status, StatusCode::OK);
    }
    let looked_at: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'auth.mfa' AND detail->>'reason' = 'wrong_code'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(looked_at, 5);

    let mut conn = db.store.pool().acquire().await?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'noc'")
        .fetch_one(&mut *conn)
        .await?;
    assert!(!sentinel_store::users::record_sign_in(&mut conn, id).await?);
    assert!(
        sentinel_store::users::locked_for_seconds(&mut conn, id)
            .await?
            .is_some()
    );
    sqlx::query("UPDATE users SET locked_until = now() - interval '1 second'")
        .execute(&mut *conn)
        .await?;
    assert!(sentinel_store::users::record_sign_in(&mut conn, id).await?);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

/// Signing in with the second step covers the whole session (owner,
/// 2026-12-29). The audit log says who did what.
#[tokio::test]
async fn signing_in_once_is_enough_for_sensitive_actions() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let (_, codes, full) = enroll(&state).await?;
    let user: i64 = sqlx::query_scalar("SELECT user_id FROM sessions WHERE NOT mfa_pending")
        .fetch_one(db.store.pool())
        .await?;
    sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 1) ON CONFLICT DO NOTHING")
        .bind(user)
        .execute(db.store.pool())
        .await?;
    let host: i64 = sqlx::query_scalar(
        "INSERT INTO hosts (folder_id, name, address) VALUES (1, 'web-01', '10.20.0.5') RETURNING id",
    )
    .fetch_one(db.store.pool())
    .await?;
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '10 hours'")
        .execute(db.store.pool())
        .await?;

    let hosts = format!("/api/v2/hosts/{host}");
    let secret = json!({"changes": {"smtp.password": "not-a-real-one"}});
    let token = json!({"name": "export", "scope": "read"});
    for (method, path, body, action) in [
        ("DELETE", hosts.as_str(), None, "host.delete"),
        ("PUT", "/api/v2/settings", Some(secret), "setting.create"),
        ("POST", "/api/v2/tokens", Some(token), "api_token.create"),
        (
            "POST",
            "/api/v2/auth/mfa/recovery-codes",
            None,
            "auth.recovery_codes_regenerated",
        ),
    ] {
        let r = api(&state, method, path, Some(&full), body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        let by: Vec<i64> = sqlx::query_scalar("SELECT actor_id FROM audit_log WHERE action = $1")
            .bind(action)
            .fetch_all(db.store.pool())
            .await?;
        assert_eq!(by, [user], "{action}");
    }

    // Old recovery codes stopped working when new ones were made.
    let (_, pending) = sign_in(&state).await?;
    let old = Some(json!({"recovery_code": codes[0]}));
    let r = api(&state, "POST", "/api/v2/auth/mfa/verify", Some(&pending), old).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Half a sign-in is still none.
    let r = api(&state, "GET", "/api/v2/hosts", Some(&pending), None).await?;
    assert_eq!((r.status, r.code()), (StatusCode::UNAUTHORIZED, "mfa_required"));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_authenticator_can_be_replaced_from_the_profile() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let (old, recovery, full) = enroll(&state).await?;
    let post = async |path: &str, cookie: &str, body: Option<Value>| {
        api(&state, "POST", path, Some(cookie), body).await
    };
    const START: &str = "/api/v2/auth/authenticator";
    const CONFIRM: &str = "/api/v2/auth/authenticator/confirm";

    // Nothing was started yet.
    let r = post(CONFIRM, &full, Some(json!({"code": code(&old, 1)}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(START, &full, None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let new = base32_decode(r.body["secret"].as_str().unwrap_or_default());
    assert_ne!(new, old);

    // The old app works until the new one is confirmed.
    let (_, pending) = sign_in(&state).await?;
    let r = post(
        "/api/v2/auth/mfa/verify",
        &pending,
        Some(json!({"code": code(&new, 0)})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(
        "/api/v2/auth/mfa/verify",
        &pending,
        Some(json!({"code": code(&old, 1)})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    let r = post(CONFIRM, &full, Some(json!({"code": code(&old, 1)}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(CONFIRM, &full, Some(json!({"code": code(&new, 0)}))).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["recovery_codes"], Value::Null);
    let (_, pending) = sign_in(&state).await?;
    let r = post(
        "/api/v2/auth/mfa/verify",
        &pending,
        Some(json!({"code": code(&old, 1)})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = post(
        "/api/v2/auth/mfa/verify",
        &pending,
        Some(json!({"code": code(&new, 1)})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Recovery codes were not replaced.
    let (_, pending) = sign_in(&state).await?;
    let r = post(
        "/api/v2/auth/mfa/verify",
        &pending,
        Some(json!({"recovery_code": recovery[0]})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn an_account_can_do_without_a_second_step() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let post = async |path: &str, cookie: &str, body: Option<Value>| {
        api(&state, "POST", path, Some(cookie), body).await
    };
    sqlx::query("UPDATE users SET second_step_required = false")
        .execute(db.store.pool())
        .await?;

    // The password signs in fully.
    let (r, full) = sign_in(&state).await?;
    assert_eq!(r.body["next"], "done", "{}", r.body);
    let me = api(&state, "GET", "/api/v2/auth/me", Some(&full), None).await?;
    assert_eq!(me.status, StatusCode::OK);

    // Setting up an app turns the second step on, with recovery codes.
    let r = post("/api/v2/auth/authenticator", &full, None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let secret = base32_decode(r.body["secret"].as_str().unwrap_or_default());
    let r = post(
        "/api/v2/auth/authenticator/confirm",
        &full,
        Some(json!({"code": code(&secret, 0)})),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["recovery_codes"].as_array().map(Vec::len), Some(10));
    let (r, pending) = sign_in(&state).await?;
    assert_eq!(r.body["next"], "mfa", "{}", r.body);
    let me = api(&state, "GET", "/api/v2/auth/me", Some(&pending), None).await?;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);

    // Turned off again, the app that is there is not asked for.
    sqlx::query("UPDATE users SET second_step_required = false")
        .execute(db.store.pool())
        .await?;
    let (r, _) = sign_in(&state).await?;
    assert_eq!(r.body["next"], "done", "{}", r.body);

    db.drop_db().await?;
    Ok(())
}
