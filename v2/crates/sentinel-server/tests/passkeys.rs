//! HTTP tests for passkeys (task B4), against a test database (they skip
//! without one; see `scripts/test-db.sh`). The test plays the browser and
//! uses a software authenticator from webauthn-authenticator-rs.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;
use webauthn_authenticator_rs::WebauthnAuthenticator;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;
use webauthn_rs::prelude::{CreationChallengeResponse, RequestChallengeResponse, Url};

const PASSWORD: &str = "correct horse battery staple";
const SITE: &str = "https://monitor.example.org";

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

/// A state with one user, `noc`, and the external URL set (passkeys need
/// HTTPS and a host name; the test server itself is plain HTTP).
async fn setup(db: &TestDb) -> Result<AppState> {
    let state = state(db)?;
    let def = SettingDef::find("general.external_url").ok_or_else(|| anyhow!("no setting"))?;
    state
        .settings
        .set(def, &json!(SITE), &Actor::system("test"), &Origin::default())
        .await?;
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

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Reply {
    fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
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

async fn api(
    state: &AppState,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Result<Reply> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "monitor.example.org");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    let req = match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))?,
        None => b.body(Body::empty())?,
    };
    call(app(state.clone()), req).await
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

fn site() -> Result<Url> {
    Ok(Url::parse(SITE)?)
}

/// Adds a passkey with `key` as the browser would. Returns the reply and
/// the user handle the server gave the passkey.
async fn add_passkey(
    state: &AppState,
    key: &mut SoftPasskey,
    cookie: &str,
    name: &str,
) -> Result<(Reply, String)> {
    let start = api(
        state,
        "POST",
        "/api/v2/auth/passkeys/register/start",
        Some(cookie),
        None,
    )
    .await?;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let options = &start.body["options"];
    assert_eq!(
        options["publicKey"]["authenticatorSelection"]["residentKey"],
        "preferred"
    );
    assert_eq!(options["publicKey"]["rp"]["id"], "monitor.example.org");
    let handle = options["publicKey"]["user"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let options: CreationChallengeResponse = serde_json::from_value(options.clone())?;
    let credential = key
        .do_registration(site()?, options)
        .map_err(|e| anyhow!("authenticator: {e:?}"))?;
    let finish = api(
        state,
        "POST",
        "/api/v2/auth/passkeys/register/finish",
        Some(cookie),
        Some(json!({
            "ceremony": start.body["ceremony"],
            "name": name,
            "credential": credential,
        })),
    )
    .await?;
    Ok((finish, handle))
}

/// Answers a passkey check (the second step) with `key`.
async fn check_passkey(state: &AppState, key: &mut SoftPasskey, cookie: &str) -> Result<Reply> {
    let start = api(
        state,
        "POST",
        "/api/v2/auth/mfa/passkey/start",
        Some(cookie),
        None,
    )
    .await?;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let options: RequestChallengeResponse = serde_json::from_value(start.body["options"].clone())?;
    let credential = key
        .do_authentication(site()?, options)
        .map_err(|e| anyhow!("authenticator: {e:?}"))?;
    api(
        state,
        "POST",
        "/api/v2/auth/mfa/passkey/finish",
        Some(cookie),
        Some(json!({"ceremony": start.body["ceremony"], "credential": credential})),
    )
    .await
}

async fn audit_count(db: &TestDb, action: &str) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = $1")
            .bind(action)
            .fetch_one(db.store.pool())
            .await?,
    )
}

/// Signs in and sets up a passkey as the first second step. Returns the
/// full session cookie and the passkey's user handle.
async fn enroll(state: &AppState, key: &mut SoftPasskey) -> Result<(String, String)> {
    let (r, pending) = sign_in(state).await?;
    assert_eq!(r.body["next"], "mfa_setup");
    let (added, handle) = add_passkey(state, key, &pending, "Work laptop").await?;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    assert_eq!(added.body["recovery_codes"].as_array().map(Vec::len), Some(10));
    let full = added.cookie().ok_or_else(|| anyhow!("no cookie"))?;
    // The pending cookie is replaced, not upgraded.
    let old = api(state, "GET", "/api/v2/auth/me", Some(&pending), None).await?;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    Ok((full, handle))
}

#[tokio::test]
async fn a_passkey_can_be_the_second_step() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let mut key = SoftPasskey::new(true);
    let (full, _) = enroll(&state, &mut key).await?;

    let me = api(&state, "GET", "/api/v2/auth/me", Some(&full), None).await?;
    assert_eq!(me.status, StatusCode::OK);
    let status = api(&state, "GET", "/api/v2/auth/mfa", Some(&full), None).await?;
    assert_eq!(status.body["passkeys"], 1);
    assert_eq!(status.body["authenticator"], false);
    assert_eq!(status.body["recovery_codes_left"], 10);
    let list = api(&state, "GET", "/api/v2/auth/passkeys", Some(&full), None).await?;
    assert_eq!(list.body[0]["name"], "Work laptop");
    assert_eq!(audit_count(&db, "auth.passkey_added").await?, 1);

    // Next sign-in asks for the passkey. Setting up something else instead
    // would skip it, so that is refused.
    let (r, pending) = sign_in(&state).await?;
    assert_eq!(r.body["next"], "mfa");
    assert_eq!(
        r.body["second_steps"],
        json!({"authenticator": false, "passkey": true})
    );
    for path in [
        "/api/v2/auth/mfa/authenticator",
        "/api/v2/auth/passkeys/register/start",
    ] {
        let r = api(&state, "POST", path, Some(&pending), None).await?;
        assert_eq!(r.status, StatusCode::CONFLICT, "{path}: {}", r.body);
    }

    // Another authenticator's answer does not pass.
    let mut other = SoftPasskey::new(true);
    let start = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/passkey/start",
        Some(&pending),
        None,
    )
    .await?;
    let options: RequestChallengeResponse = serde_json::from_value(start.body["options"].clone())?;
    assert!(other.do_authentication(site()?, options).is_err());

    let ok = check_passkey(&state, &mut key, &pending).await?;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    let full = ok.cookie().ok_or_else(|| anyhow!("no cookie"))?;
    let me = api(&state, "GET", "/api/v2/auth/me", Some(&full), None).await?;
    assert_eq!(me.status, StatusCode::OK);
    let used: Option<String> = sqlx::query_scalar("SELECT last_used_at::text FROM passkeys")
        .fetch_one(db.store.pool())
        .await?;
    assert!(used.is_some());
    Ok(())
}

#[tokio::test]
async fn passkey_answers_sent_at_once_count_one_by_one() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let mut key = SoftPasskey::new(true);
    enroll(&state, &mut key).await?;
    let (_, pending) = sign_in(&state).await?;
    let start = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/passkey/start",
        Some(&pending),
        None,
    )
    .await?;
    let options: RequestChallengeResponse = serde_json::from_value(start.body["options"].clone())?;
    let credential = key
        .do_authentication(site()?, options)
        .map_err(|e| anyhow!("authenticator: {e:?}"))?;
    // An answer to a question that was never asked.
    let tries = (0..20).map(|_| {
        api(
            &state,
            "POST",
            "/api/v2/auth/mfa/passkey/finish",
            Some(&pending),
            Some(json!({"ceremony": "not-asked", "credential": credential})),
        )
    });
    for r in futures_util::future::join_all(tries).await {
        assert_ne!(r?.status, StatusCode::OK);
    }
    let looked_at: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'auth.mfa' AND detail->>'reason' = 'not_verified'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(looked_at, 5);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn each_challenge_is_answered_once() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let mut key = SoftPasskey::new(true);
    enroll(&state, &mut key).await?;

    let (_, pending) = sign_in(&state).await?;
    let start = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/passkey/start",
        Some(&pending),
        None,
    )
    .await?;
    let options: RequestChallengeResponse = serde_json::from_value(start.body["options"].clone())?;
    let credential = key
        .do_authentication(site()?, options)
        .map_err(|e| anyhow!("authenticator: {e:?}"))?;
    let body = json!({"ceremony": start.body["ceremony"], "credential": credential});
    let first = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/passkey/finish",
        Some(&pending),
        Some(body.clone()),
    )
    .await?;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);

    // Replaying the same answer on a new pending session fails, and counts
    // as a failure.
    let (_, pending) = sign_in(&state).await?;
    let again = api(
        &state,
        "POST",
        "/api/v2/auth/mfa/passkey/finish",
        Some(&pending),
        Some(body),
    )
    .await?;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", again.body);
    let failures: i32 = sqlx::query_scalar("SELECT failed_mfa FROM users")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(failures, 1);
    Ok(())
}

#[tokio::test]
async fn removing_keeps_the_last_one() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let mut laptop = SoftPasskey::new(true);
    let (full, _) = enroll(&state, &mut laptop).await?;

    // A second passkey, right after signing in: no new recovery codes.
    let mut phone = SoftPasskey::new(true);
    let (added, _) = add_passkey(&state, &mut phone, &full, "Phone").await?;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    assert!(added.body["recovery_codes"].is_null());
    let phone_id = added.body["passkey_id"].as_i64().unwrap_or_default();

    // Adding another lists both, so an authenticator that already holds
    // one of them declines (the software one here ignores the list).
    let start = api(
        &state,
        "POST",
        "/api/v2/auth/passkeys/register/start",
        Some(&full),
        None,
    )
    .await?;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let excluded = start.body["options"]["publicKey"]["excludeCredentials"]
        .as_array()
        .map(Vec::len);
    assert_eq!(excluded, Some(2), "{}", start.body);

    let path = format!("/api/v2/auth/passkeys/{phone_id}");
    let removed = api(&state, "DELETE", &path, Some(&full), None).await?;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert_eq!(audit_count(&db, "auth.passkey_removed").await?, 1);

    // The last second step stays.
    let list = api(&state, "GET", "/api/v2/auth/passkeys", Some(&full), None).await?;
    let last = list.body[0]["id"].as_i64().unwrap_or_default();
    let refused = api(
        &state,
        "DELETE",
        &format!("/api/v2/auth/passkeys/{last}"),
        Some(&full),
        None,
    )
    .await?;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    Ok(())
}

/// Plays a browser with a discoverable passkey: the software authenticator
/// cannot store one, so the test names the credential and adds the user
/// handle as such a passkey would.
async fn passkey_sign_in(
    state: &AppState,
    key: &mut SoftPasskey,
    handle: &str,
    cred_id: &str,
) -> Result<Reply> {
    let start = api(
        &state.clone(),
        "POST",
        "/api/v2/auth/passkey/sign-in/start",
        None,
        None,
    )
    .await?;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let mut options = start.body["options"].clone();
    assert!(options.get("mediation").is_none());
    assert_eq!(options["publicKey"]["allowCredentials"], json!([]));
    options["publicKey"]["allowCredentials"] = json!([{"type": "public-key", "id": cred_id}]);
    let options: RequestChallengeResponse = serde_json::from_value(options)?;
    let credential = key
        .do_authentication(site()?, options)
        .map_err(|e| anyhow!("authenticator: {e:?}"))?;
    let mut credential = serde_json::to_value(credential)?;
    credential["response"]["userHandle"] = json!(handle);
    api(
        state,
        "POST",
        "/api/v2/auth/passkey/sign-in/finish",
        None,
        Some(json!({"ceremony": start.body["ceremony"], "credential": credential})),
    )
    .await
}

#[tokio::test]
async fn sign_in_with_a_passkey_alone() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = setup(&db).await?;
    let mut key = SoftPasskey::new(true);
    let (_, handle) = enroll(&state, &mut key).await?;
    let cred: Vec<u8> = sqlx::query_scalar("SELECT cred_id FROM passkeys")
        .fetch_one(db.store.pool())
        .await?;
    let cred_id = URL_SAFE_NO_PAD.encode(cred);

    let ok = passkey_sign_in(&state, &mut key, &handle, &cred_id).await?;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);
    assert_eq!(ok.body["user"]["username"], "noc");
    let full = ok.cookie().ok_or_else(|| anyhow!("no cookie"))?;
    let me = api(&state, "GET", "/api/v2/auth/me", Some(&full), None).await?;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(audit_count(&db, "auth.passkey_sign_in").await?, 1);

    // A user handle nobody has fails like a wrong password.
    let stranger = URL_SAFE_NO_PAD.encode([7u8; 16]);
    let unknown = passkey_sign_in(&state, &mut key, &stranger, &cred_id).await?;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown.code(), "invalid_credentials");

    // Disabled accounts stay out.
    sqlx::query("UPDATE users SET disabled = true")
        .execute(db.store.pool())
        .await?;
    let disabled = passkey_sign_in(&state, &mut key, &handle, &cred_id).await?;
    assert_eq!(disabled.status, StatusCode::FORBIDDEN);
    assert_eq!(disabled.code(), "account_disabled");
    Ok(())
}

#[tokio::test]
async fn passkeys_need_https_and_a_host_name() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // No external URL: the request's own address (plain HTTP) is used.
    let state = state(&db)?;
    let r = api(&state, "POST", "/api/v2/auth/passkey/sign-in/start", None, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(
        r.body["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("HTTPS"),
        "{}",
        r.body
    );
    Ok(())
}
