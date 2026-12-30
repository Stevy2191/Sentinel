//! HTTP tests for sign-in sessions (task B2), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::routing::get;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::address_limit::FAILURES;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::auth::CurrentUser;
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

fn state(db: &TestDb) -> Result<AppState> {
    let store = db.store.clone();
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    // Cheap hashing, and no breach lookups (nothing listens on port 1).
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

async fn add_user(state: &AppState, name: &str, must_change: bool) -> Result<i64> {
    let pw = SecretString::from(PASSWORD);
    let (user, _) = state
        .accounts
        .create_local(
            &NewAccount {
                username: name,
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: must_change,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok(user.id)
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

    /// `name=value` of the session cookie that was set.
    fn cookie(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| !v.contains("Max-Age=0"))
            .and_then(|v| v.split(';').next())
            .map(str::to_owned)
    }

    fn set_cookie_line(&self) -> String {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    }
}

async fn call(router: Router, peer: &str, req: Request<Body>) -> Result<Reply> {
    let mut req = req;
    let addr: SocketAddr = peer.parse()?;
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

fn post(path: &str, cookie: Option<&str>, body: &Value) -> Result<Request<Body>> {
    let mut b = Request::post(path)
        .header(header::HOST, "monitor.example.org")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::USER_AGENT, "test browser");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    Ok(b.body(Body::from(body.to_string()))?)
}

fn get_req(path: &str, cookie: Option<&str>) -> Result<Request<Body>> {
    let mut b = Request::get(path).header(header::HOST, "monitor.example.org");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    Ok(b.body(Body::empty())?)
}

async fn sign_in(state: &AppState, name: &str, password: &str) -> Result<Reply> {
    call(
        app(state.clone()),
        "10.20.1.50:40000",
        post(
            "/api/v2/auth/sign-in",
            None,
            &json!({"username": name, "password": password}),
        )?,
    )
    .await
}

async fn me(state: &AppState, cookie: &str) -> Result<StatusCode> {
    Ok(call(
        app(state.clone()),
        "10.20.1.50:40000",
        get_req("/api/v2/auth/me", Some(cookie))?,
    )
    .await?
    .status)
}

/// Marks sessions waiting for the second step as done. The second step
/// itself is tested in `tests/mfa.rs`; these tests are about sessions.
async fn skip_mfa(state: &AppState) -> Result<()> {
    sqlx::query(
        "UPDATE sessions SET mfa_pending = false, mfa_at = now(), expires_at = now() + interval '30 days'
         WHERE mfa_pending",
    )
    .execute(state.store.pool())
    .await?;
    Ok(())
}

async fn signed_in(state: &AppState, name: &str) -> Result<String> {
    let r = sign_in(state, name, PASSWORD).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    skip_mfa(state).await?;
    r.cookie().ok_or_else(|| anyhow::anyhow!("no cookie"))
}

#[tokio::test]
async fn signing_in_sets_a_strict_http_only_cookie() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "noc", false).await?;

    let wrong = sign_in(&state, "noc", "not the password at all").await?;
    assert_eq!(
        (wrong.status, wrong.code()),
        (StatusCode::UNAUTHORIZED, "invalid_credentials")
    );
    assert!(wrong.cookie().is_none());
    let unknown = sign_in(&state, "nobody", PASSWORD).await?;
    assert_eq!(unknown.body, wrong.body.clone().with_request_id(&unknown.body));

    let ok = sign_in(&state, "NOC", PASSWORD).await?;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(ok.body["user"]["username"], "noc");
    let line = ok.set_cookie_line();
    assert!(line.starts_with("sentinel_session="), "{line}");
    for part in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=2592000"] {
        assert!(line.contains(part), "{part} missing in {line}");
    }
    assert!(!line.contains("Secure"), "plain HTTP cannot keep a Secure cookie");
    assert_eq!(ok.body["next"], "mfa_setup");
    let cookie = ok.cookie().unwrap_or_default();
    // The password alone is not a sign-in: the second step is still due.
    let pending = call(
        app(state.clone()),
        "10.20.1.50:40000",
        get_req("/api/v2/auth/me", Some(&cookie))?,
    )
    .await?;
    assert_eq!(
        (pending.status, pending.code()),
        (StatusCode::UNAUTHORIZED, "mfa_required")
    );
    skip_mfa(&state).await?;
    assert_eq!(me(&state, &cookie).await?, StatusCode::OK);
    let anon = call(
        app(state.clone()),
        "10.20.1.50:40000",
        get_req("/api/v2/auth/me", None)?,
    )
    .await?;
    assert_eq!(
        (anon.status, anon.code()),
        (StatusCode::UNAUTHORIZED, "unauthorized")
    );
    assert_eq!(
        me(&state, "sentinel_session=forged").await?,
        StatusCode::UNAUTHORIZED
    );

    // Only the token's hash is stored, with the client's details.
    let (hash_len, ip, agent): (i32, String, String) =
        sqlx::query_as("SELECT length(token_hash), host(source_ip), user_agent FROM sessions")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(
        (hash_len, ip.as_str(), agent.as_str()),
        (32, "10.20.1.50", "test browser")
    );
    let token = cookie
        .split_once('=')
        .map(|(_, t)| t.to_owned())
        .unwrap_or_default();
    let stored_plain: i64 =
        sqlx::query_scalar("SELECT count(*) FROM sessions WHERE token_hash = convert_to($1, 'UTF8')")
            .bind(&token)
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(stored_plain, 0);

    // Over HTTPS (through a trusted proxy) the cookie is __Host- and Secure.
    let req = Request::post("/api/v2/auth/sign-in")
        .header(header::HOST, "127.0.0.1:3101")
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-host", "monitor.example.org")
        .header(header::ORIGIN, "https://monitor.example.org")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"username": "noc", "password": PASSWORD}).to_string(),
        ))?;
    let secure = call(app(state.clone()), "127.0.0.1:40000", req).await?;
    let line = secure.set_cookie_line();
    assert!(
        line.starts_with("__Host-sentinel_session=") && line.ends_with("; Secure"),
        "{line}"
    );

    // A sign-in form on another site cannot sign anyone in (login CSRF).
    let mut req = post(
        "/api/v2/auth/sign-in",
        None,
        &json!({"username": "noc", "password": PASSWORD}),
    )?;
    req.headers_mut()
        .insert(header::ORIGIN, "https://evil.example.org".parse()?);
    let r = call(app(state.clone()), "10.20.1.50:40000", req).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    db.drop_db().await?;
    Ok(())
}

/// Compares error bodies without their request ids.
trait WithRequestId {
    fn with_request_id(self, other: &Value) -> Value;
}

impl WithRequestId for Value {
    fn with_request_id(mut self, other: &Value) -> Value {
        self["error"]["request_id"] = other["error"]["request_id"].clone();
        self
    }
}

#[tokio::test]
async fn locked_and_disabled_accounts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "noc", false).await?;
    for _ in 0..10 {
        sign_in(&state, "noc", "not the password at all").await?;
    }
    let locked = sign_in(&state, "noc", PASSWORD).await?;
    assert_eq!(
        (locked.status, locked.code()),
        (StatusCode::UNAUTHORIZED, "invalid_credentials")
    );

    sqlx::query("UPDATE users SET locked_until = NULL, disabled = true")
        .execute(db.store.pool())
        .await?;
    let disabled = sign_in(&state, "noc", PASSWORD).await?;
    assert_eq!(
        (disabled.status, disabled.code()),
        (StatusCode::FORBIDDEN, "account_disabled")
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn sessions_end_on_sign_out_revocation_idle_and_expiry() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    let id = add_user(&state, "noc", false).await?;
    let exec = |sql: &'static str| sqlx::query(sql).execute(db.store.pool());

    // Sign out ends this session only and clears the cookie.
    let a = signed_in(&state, "noc").await?;
    let b = signed_in(&state, "noc").await?;
    let out = call(
        app(state.clone()),
        "10.20.1.50:40000",
        post("/api/v2/auth/sign-out", Some(&a), &json!({}))?,
    )
    .await?;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert!(out.set_cookie_line().contains("Max-Age=0"));
    assert_eq!(me(&state, &a).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&state, &b).await?, StatusCode::OK);
    // Signing out without a session still clears cookies.
    let out = call(
        app(state.clone()),
        "10.20.1.50:40000",
        post("/api/v2/auth/sign-out", None, &json!({}))?,
    )
    .await?;
    assert_eq!(out.status, StatusCode::NO_CONTENT);

    // Sign out everywhere.
    let c = signed_in(&state, "noc").await?;
    let r = call(
        app(state.clone()),
        "10.20.1.50:40000",
        post("/api/v2/auth/sign-out-everywhere", Some(&c), &json!({}))?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(me(&state, &b).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&state, &c).await?, StatusCode::UNAUTHORIZED);

    // A bumped token_version (role change, password reset) ends sessions.
    let d = signed_in(&state, "noc").await?;
    exec("UPDATE users SET token_version = token_version + 1").await?;
    assert_eq!(me(&state, &d).await?, StatusCode::UNAUTHORIZED);

    // Disabled users lose their sessions at once.
    let e = signed_in(&state, "noc").await?;
    exec("UPDATE users SET disabled = true").await?;
    assert_eq!(me(&state, &e).await?, StatusCode::UNAUTHORIZED);
    exec("UPDATE users SET disabled = false").await?;
    assert_eq!(me(&state, &e).await?, StatusCode::OK);

    // Use slides the expiry; past it, the session is gone.
    exec("UPDATE sessions SET last_seen_at = now() - interval '2 minutes', expires_at = now() + interval '1 hour'")
        .await?;
    assert_eq!(me(&state, &e).await?, StatusCode::OK);
    let days: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM max(expires_at) - now())::float8 / 86400 FROM sessions",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert!(days > 29.9, "{days}");
    exec("UPDATE sessions SET expires_at = now() - interval '1 second'").await?;
    assert_eq!(me(&state, &e).await?, StatusCode::UNAUTHORIZED);

    // Idle timeout (setting, minutes).
    let f = signed_in(&state, "noc").await?;
    let def = SettingDef::find("security.session_idle_minutes").expect("registered");
    state
        .settings
        .set(def, &json!(30), &Actor::system("test"), &Origin::default())
        .await?;
    exec("UPDATE sessions SET last_seen_at = now() - interval '20 minutes'").await?;
    assert_eq!(me(&state, &f).await?, StatusCode::OK);
    exec("UPDATE sessions SET last_seen_at = now() - interval '31 minutes'").await?;
    assert_eq!(me(&state, &f).await?, StatusCode::UNAUTHORIZED);

    // Purging removes expired and revoked rows.
    let g = signed_in(&state, "noc").await?;
    exec("UPDATE sessions SET expires_at = now() - interval '1 second' WHERE last_seen_at < now() - interval '1 minute'")
        .await?;
    assert!(db.store.purge_sessions().await? >= 1);
    assert_eq!(me(&state, &g).await?, StatusCode::OK);

    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action IN ('auth.sign_out', 'auth.sign_out_everywhere')
           AND actor_id = $1 AND source_ip = '10.20.1.50'",
    )
    .bind(id)
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(audited, 2);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn changing_the_password_ends_other_sessions() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "ops", true).await?;
    let here = signed_in(&state, "ops").await?;
    let other = signed_in(&state, "ops").await?;

    // A pending password change blocks everything but the change itself.
    let probe = Router::new()
        .route(
            "/probe",
            get(|CurrentUser(u): CurrentUser| async move { u.user.username }),
        )
        .with_state(state.clone());
    let r = call(probe.clone(), "10.20.1.50:40000", get_req("/probe", Some(&here))?).await?;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::FORBIDDEN, "password_change_required")
    );
    assert_eq!(me(&state, &here).await?, StatusCode::OK);

    let change = |cookie: &str, current: &str, new: &str| -> Result<Request<Body>> {
        post(
            "/api/v2/auth/password",
            Some(cookie),
            &json!({"current_password": current, "new_password": new}),
        )
    };
    let r = call(
        app(state.clone()),
        "10.20.1.50:40000",
        change(&here, "wrong current one", "a new long password")?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body["error"]["fields"]["current_password"].is_string(),
        "{}",
        r.body
    );
    let r = call(
        app(state.clone()),
        "10.20.1.50:40000",
        change(&here, PASSWORD, "short")?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body["error"]["fields"]["new_password"]
            .as_str()
            .is_some_and(|m| m.contains("14 characters")),
        "{}",
        r.body
    );
    let r = call(
        app(state.clone()),
        "10.20.1.50:40000",
        change(&here, PASSWORD, PASSWORD)?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "reuse is refused");

    let r = call(
        app(state.clone()),
        "10.20.1.50:40000",
        change(&here, PASSWORD, "a brand new long password")?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["user"]["must_change_password"], false);
    let fresh = r.cookie().unwrap_or_default();
    assert_eq!(me(&state, &here).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&state, &other).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&state, &fresh).await?, StatusCode::OK);
    let r = call(probe, "10.20.1.50:40000", get_req("/probe", Some(&fresh))?).await?;
    assert_eq!(r.status, StatusCode::OK);

    let ok = sign_in(&state, "ops", "a brand new long password").await?;
    assert_eq!(ok.status, StatusCode::OK);
    db.drop_db().await?;
    Ok(())
}

fn with_method(mut req: Request<Body>, method: &str) -> Result<Request<Body>> {
    *req.method_mut() = method.parse()?;
    Ok(req)
}

#[tokio::test]
async fn own_sessions_are_listed_and_ended() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "noc", false).await?;
    add_user(&state, "other", false).await?;
    let mine = signed_in(&state, "noc").await?;
    let laptop = signed_in(&state, "noc").await?;
    let phone = signed_in(&state, "noc").await?;
    let theirs = signed_in(&state, "other").await?;
    // Waiting for the second step: not signed in yet, so not listed.
    sign_in(&state, "noc", PASSWORD).await?;

    let peer = "10.20.1.50:40000";
    let list = async |cookie: &str| -> Result<Vec<Value>> {
        let r = call(
            app(state.clone()),
            peer,
            get_req("/api/v2/auth/sessions", Some(cookie))?,
        )
        .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        Ok(serde_json::from_value(r.body)?)
    };
    let all = list(&mine).await?;
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all.iter().filter(|s| s["current"] == true).count(), 1);
    assert_eq!(all[0]["user_agent"], "test browser");
    assert_eq!(all[0]["source_ip"], "10.20.1.50");
    let id_of = async |cookie: &str| -> Result<i64> {
        let all = list(cookie).await?;
        let own = all.iter().find(|s| s["current"] == true);
        Ok(own.and_then(|s| s["id"].as_i64()).unwrap_or_default())
    };

    let end = async |id: i64| -> Result<StatusCode> {
        let req = with_method(
            get_req(&format!("/api/v2/auth/sessions/{id}"), Some(&mine))?,
            "DELETE",
        )?;
        Ok(call(app(state.clone()), peer, req).await?.status)
    };
    assert_eq!(end(id_of(&laptop).await?).await?, StatusCode::NO_CONTENT);
    assert_eq!(me(&state, &laptop).await?, StatusCode::UNAUTHORIZED);
    // Someone else's session is "not found".
    assert_eq!(end(id_of(&theirs).await?).await?, StatusCode::NOT_FOUND);

    let r = call(
        app(state.clone()),
        peer,
        post("/api/v2/auth/sign-out-others", Some(&mine), &json!({}))?,
    )
    .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(me(&state, &phone).await?, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&state, &mine).await?, StatusCode::OK);
    assert_eq!(me(&state, &theirs).await?, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn preferences_are_kept_per_user_and_checked() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "noc", false).await?;
    add_user(&state, "other", false).await?;
    let mine = signed_in(&state, "noc").await?;
    let theirs = signed_in(&state, "other").await?;
    let peer = "10.20.1.50:40000";
    let change = async |body: Value| -> Result<Reply> {
        let req = with_method(post("/api/v2/auth/preferences", Some(&mine), &body)?, "PATCH")?;
        call(app(state.clone()), peer, req).await
    };
    let prefs = async |cookie: &str| -> Result<Value> {
        let r = call(
            app(state.clone()),
            peer,
            get_req("/api/v2/auth/me", Some(cookie))?,
        )
        .await?;
        Ok(r.body["preferences"].clone())
    };
    assert_eq!(prefs(&mine).await?["theme"], Value::Null);

    let r =
        change(json!({"theme": "light", "time_zone": "America/Chicago", "closed_groups": ["Admin"]})).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Only what was sent changes; null goes back to the default.
    let r =
        change(json!({"time_zone": null, "start_page": "/problems", "fun": false, "getting_started": false}))
            .await?;
    assert_eq!(
        r.body,
        json!({"theme": "light", "time_zone": null, "start_page": "/problems", "fun": false, "closed_groups": ["Admin"], "getting_started": false, "overview_page": null})
    );
    assert_eq!(prefs(&mine).await?, r.body);
    assert_eq!(prefs(&theirs).await?["theme"], Value::Null);

    for (bad, field) in [
        (json!({"time_zone": "Mars/Olympus"}), "time_zone"),
        (json!({"start_page": "https://evil.example"}), "start_page"),
        (json!({"closed_groups": [""]}), "closed_groups"),
    ] {
        let r = change(bad).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }
    assert!(change(json!({"theme": "pink"})).await?.status.is_client_error());

    // Something a later version stored never locks anyone out.
    sqlx::query("UPDATE users SET preferences = '{\"theme\": \"sepia\"}'")
        .execute(state.store.pool())
        .await?;
    assert_eq!(prefs(&mine).await?["theme"], Value::Null);
    Ok(())
}

#[tokio::test]
async fn an_address_that_keeps_failing_is_refused_for_a_while() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    add_user(&state, "noc", false).await?;

    let try_from = async |peer: &str, name: &str, password: &str| {
        call(
            app(state.clone()),
            peer,
            post(
                "/api/v2/auth/sign-in",
                None,
                &json!({"username": name, "password": password}),
            )?,
        )
        .await
    };
    // Many names from one address: no account ever locks.
    let spray = (0..FAILURES).map(|i| {
        try_from(
            "203.0.113.5:40000",
            if i % 2 == 0 { "nobody" } else { "noone" },
            PASSWORD,
        )
    });
    for r in futures_util::future::join_all(spray).await {
        assert_eq!(r?.code(), "invalid_credentials");
    }
    for _ in 0..3 {
        // Even the right password: nothing is checked any more.
        let r = try_from("203.0.113.5:40001", "noc", PASSWORD).await?;
        assert_eq!(
            (r.status, r.code()),
            (StatusCode::TOO_MANY_REQUESTS, "rate_limited")
        );
        let wait: u64 = r.headers[header::RETRY_AFTER].to_str()?.parse()?;
        assert!((1..=601).contains(&wait), "{wait}");
        assert_eq!(
            r.body["error"]["message"],
            "Too many failed sign-ins from this address. Try again in 10 min."
        );
    }
    // Another address is not affected.
    let r = try_from("203.0.113.6:40000", "noc", PASSWORD).await?;
    assert_eq!(r.status, StatusCode::OK);
    // One entry for the whole flood.
    let blocked: Vec<String> =
        sqlx::query_scalar("SELECT host(source_ip) FROM audit_log WHERE action = 'auth.address_blocked'")
            .fetch_all(db.store.pool())
            .await?;
    assert_eq!(blocked, ["203.0.113.5"]);
    db.drop_db().await?;
    Ok(())
}
