//! HTTP tests for roles, site scopes and invitations (task B6), against a
//! test database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Reply {
    fn ids(&self) -> Vec<i64> {
        self.body
            .as_array()
            .map(|a| a.iter().filter_map(|v| v["id"].as_i64()).collect())
            .unwrap_or_default()
    }
}

/// A signed-in user.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
    async fn send(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Reply> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org");
        if !self.cookie.is_empty() {
            b = b.header(header::COOKIE, &self.cookie);
        }
        let mut req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string()))?,
            None => b.body(Body::empty())?,
        };
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(self.state.clone()).oneshot(req).await?;
        let status = res.status();
        if let Some(c) = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
        {
            c.clone_into(&mut self.cookie);
        }
        let bytes = res.into_body().collect().await?.to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(Reply { status, body })
    }

    async fn id(&mut self, method: &str, path: &str, body: Value) -> Result<i64> {
        let r = self.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{path}: {}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

type Outbox = Arc<Mutex<Vec<Email>>>;

/// A state with captured mail and the external URL set.
async fn state(db: &TestDb) -> Result<(AppState, Outbox)> {
    let store = db.store.clone();
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    let (mailer, outbox) = Mailer::capture();
    let accounts = Accounts::with(
        store.clone(),
        settings.clone(),
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    )
    .with_mailer(mailer);
    let def = SettingDef::find("general.external_url").ok_or_else(|| anyhow!("no setting"))?;
    settings
        .set(
            def,
            &json!("https://monitor.example.org"),
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok((
        AppState {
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
        },
        outbox,
    ))
}

/// Makes a local account (a Viewer) and returns its id.
async fn account(state: &AppState, username: &str) -> Result<i64> {
    let pw = SecretString::from(PASSWORD);
    let user = state
        .accounts
        .create_local(
            &NewAccount {
                username,
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok(user.0.id)
}

/// Signs in, with the second step just passed.
async fn sign_in(state: &AppState, username: &str) -> Result<Client> {
    let mut c = Client {
        state: state.clone(),
        cookie: String::new(),
    };
    let r = c
        .send(
            "POST",
            "/api/v2/auth/sign-in",
            Some(json!({"username": username, "password": PASSWORD})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(state.store.pool())
        .await?;
    Ok(c)
}

/// An administrator (`noc`), signed in.
async fn admin(state: &AppState) -> Result<(i64, Client)> {
    let id = account(state, "noc").await?;
    sqlx::query("UPDATE user_roles SET role_id = 1 WHERE user_id = $1")
        .bind(id)
        .execute(state.store.pool())
        .await?;
    Ok((id, sign_in(state, "noc").await?))
}

/// HQ and Annex sites with a host each: (hq, annex, hq_host, annex_host).
async fn sites(c: &mut Client) -> Result<(i64, i64, i64, i64)> {
    let hq = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "HQ", "site": {}}),
        )
        .await?;
    let annex = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "Annex", "site": {}}),
        )
        .await?;
    let hq_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "core-sw-01", "address": "10.20.0.2"}),
        )
        .await?;
    let annex_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": annex, "name": "annex-sw-01", "address": "10.20.8.2"}),
        )
        .await?;
    Ok((hq, annex, hq_host, annex_host))
}

#[tokio::test]
async fn roles_can_be_made_changed_and_deleted() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;

    let perms = noc.send("GET", "/api/v2/permissions", None).await?;
    assert!(
        perms
            .body
            .as_array()
            .is_some_and(|a| a.iter().any(|p| p["key"] == "users.manage")),
        "{}",
        perms.body
    );
    let roles = noc.send("GET", "/api/v2/roles", None).await?;
    assert_eq!(roles.ids(), vec![1, 2, 3]);
    assert_eq!(roles.body[0]["admin"], true);

    let r = noc
        .send(
            "POST",
            "/api/v2/roles",
            Some(json!({"name": "x", "permissions": ["root"]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = noc
        .send("POST", "/api/v2/roles", Some(json!({"name": "viewer"})))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = noc
        .send(
            "PUT",
            "/api/v2/roles/2",
            Some(json!({"name": "Operator", "permissions": []})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = noc.send("DELETE", "/api/v2/roles/3", None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    let desk = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Help desk", "permissions": ["problems.act"]}),
        )
        .await?;
    let ann = account(&state, "ann").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{ann}/access"),
            Some(json!({"role_id": desk})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Changing the role signs its holders out, so it applies at once.
    let mut a = sign_in(&state, "ann").await?;
    assert_eq!(
        a.send("GET", "/api/v2/auth/me", None).await?.status,
        StatusCode::OK
    );
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/roles/{desk}"),
            Some(json!({"name": "Help desk", "permissions": ["problems.act", "tools.use"]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["users"], 1);
    assert_eq!(
        a.send("GET", "/api/v2/auth/me", None).await?.status,
        StatusCode::UNAUTHORIZED
    );

    // In use: not deleted.
    let r = noc.send("DELETE", &format!("/api/v2/roles/{desk}"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    noc.send(
        "PUT",
        &format!("/api/v2/users/{ann}/access"),
        Some(json!({"role_id": 3})),
    )
    .await?;
    let r = noc.send("DELETE", &format!("/api/v2/roles/{desk}"), None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);

    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE target_type IN ('role', 'user_access')")
            .fetch_one(state.store.pool())
            .await?;
    assert!(audited >= 5, "{audited}");
    Ok(())
}

/// A role's start page: for built-in roles too, without signing anyone out.
#[tokio::test]
async fn a_role_has_a_page_to_start_on() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let ann = account(&state, "ann").await?;
    let mut a = sign_in(&state, "ann").await?;
    let me = a.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["start_page"], Value::Null);

    let mut viewer = noc.send("GET", "/api/v2/roles", None).await?.body[2].clone();
    assert_eq!(viewer["start_page"], Value::Null);
    viewer["start_page"] = json!("//evil.example");
    let r = noc.send("PUT", "/api/v2/roles/3", Some(viewer.clone())).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert!(r.body["error"]["fields"]["start_page"].is_string(), "{}", r.body);
    viewer["start_page"] = json!("/problems");
    let r = noc.send("PUT", "/api/v2/roles/3", Some(viewer.clone())).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["start_page"], "/problems");
    // Nothing else of a built-in role changes.
    viewer["description"] = json!("Mine");
    let r = noc.send("PUT", "/api/v2/roles/3", Some(viewer)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    // Still signed in.
    let me = a.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["start_page"], "/problems", "{}", me.body);

    // A role of one's own goes before a built-in one.
    let lead = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Lead", "permissions": ["users.manage"], "start_page": "/hosts"}),
        )
        .await?;
    noc.send(
        "PUT",
        &format!("/api/v2/users/{ann}/access"),
        Some(json!({"role_ids": [3, lead]})),
    )
    .await?;
    let mut a = sign_in(&state, "ann").await?;
    let me = a.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["start_page"], "/hosts", "{}", me.body);

    // Someone who is no administrator leaves the Administrator role alone.
    let mut top = noc.send("GET", "/api/v2/roles", None).await?.body[0].clone();
    top["start_page"] = json!("/hosts");
    // The shorthand would add a second grant.
    top["permissions"] = json!([]);
    let r = a.send("PUT", "/api/v2/roles/1", Some(top.clone())).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = noc.send("PUT", "/api/v2/roles/1", Some(top)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Taken away again.
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/roles/{lead}"),
            Some(json!({"name": "Lead", "permissions": ["users.manage"]})),
        )
        .await?;
    assert_eq!(r.body["start_page"], Value::Null, "{}", r.body);
    let me = a.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["start_page"], "/problems", "{}", me.body);
    Ok(())
}

#[tokio::test]
async fn there_is_always_an_administrator() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let (hq, ..) = sites(&mut noc).await?;

    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 3})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    // Administrators are never limited to sites.
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 1, "scope": [hq]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 2, "scope": [999_999]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    // With a second administrator, the first can step down.
    let second = account(&state, "second").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{second}/access"),
            Some(json!({"role_id": 1})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 2})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Changes need a recent second step.
    let mut s = sign_in(&state, "second").await?;
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 day'")
        .execute(state.store.pool())
        .await?;
    let r = s
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 3})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert_eq!(r.body["error"]["code"], "mfa_step_up_required");
    Ok(())
}

#[tokio::test]
async fn user_managers_cannot_grant_more_than_they_have() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let (hq, annex, ..) = sites(&mut noc).await?;
    let lead = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Site lead", "permissions": ["users.manage", "inventory.edit"]}),
        )
        .await?;
    let lead_id = account(&state, "lead").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{lead_id}/access"),
            Some(json!({"role_id": lead, "scope": [annex]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let other = account(&state, "other").await?;
    // An account seeing every site is beyond a site lead; one at the
    // Annex is theirs to manage.
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{other}/access"),
            Some(json!({"role_id": 3, "scope": [annex]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut l = sign_in(&state, "lead").await?;

    let put = |role: i64, scope: Value| {
        (
            format!("/api/v2/users/{other}/access"),
            json!({"role_id": role, "scope": scope}),
        )
    };
    // Not Administrator, not a role with permissions they lack, not
    // everywhere, not another site.
    for (role, scope) in [
        (1, json!([])),
        (2, json!([annex])),
        (3, json!([])),
        (3, json!([hq])),
    ] {
        let (path, body) = put(role, scope);
        let r = l.send("PUT", &path, Some(body.clone())).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{body}: {}", r.body);
    }
    // Their own role at the Annex is fine.
    let (path, body) = put(lead, json!([annex]));
    let r = l.send("PUT", &path, Some(body)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // They cannot touch an administrator, nor make a role above them.
    let r = l
        .send(
            "PUT",
            &format!("/api/v2/users/{noc_id}/access"),
            Some(json!({"role_id": 3, "scope": [annex]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = l
        .send(
            "POST",
            "/api/v2/roles",
            Some(json!({"name": "Bigger", "permissions": ["settings.manage"]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

/// Accounts are made with a first password, changed, disabled and unlocked
/// by an administrator.
#[tokio::test]
async fn administrators_look_after_accounts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let (hq, ..) = sites(&mut noc).await?;
    let new = |name: &str, password: &str, roles: Value| {
        json!({"username": name, "display_name": "Sam Rivera", "email": "sam@example.org",
               "password": password, "role_ids": roles, "scope": [hq]})
    };

    // Nothing is made when a field is wrong.
    for (body, field) in [
        (new("sam", "short", json!([3])), "password"),
        (new("no spaces", PASSWORD, json!([3])), "username"),
        (new("NOC", PASSWORD, json!([3])), "username"),
        (new("sam", PASSWORD, json!([])), "role_ids"),
    ] {
        let r = noc.send("POST", "/api/v2/users", Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    let r = noc
        .send("POST", "/api/v2/users", Some(new("sam", PASSWORD, json!([3]))))
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["roles"][0]["id"], 3);
    assert_eq!(r.body["scope"][0]["id"], hq);
    let sam = r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let path = format!("/api/v2/users/{sam}");

    // Its owner must pick their own password.
    let mut s = sign_in(&state, "sam").await?;
    let r = s.send("GET", "/api/v2/hosts", None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);

    // A new password ends a lockout and their sessions.
    sqlx::query("UPDATE users SET locked_until = now() + interval '10 minutes' WHERE id = $1")
        .bind(sam)
        .execute(state.store.pool())
        .await?;
    let users = noc.send("GET", "/api/v2/users", None).await?;
    let locked = |r: &Reply| {
        r.body
            .as_array()
            .and_then(|a| a.iter().find(|u| u["id"] == sam))
            .map(|u| u["locked"].clone())
    };
    assert_eq!(locked(&users), Some(json!(true)));
    let r = noc
        .send(
            "POST",
            &format!("{path}/password"),
            Some(json!({"password": "another long passphrase"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let users = noc.send("GET", "/api/v2/users", None).await?;
    assert_eq!(locked(&users), Some(json!(false)));
    let r = s.send("GET", "/api/v2/hosts", None).await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.body);

    // A lost phone: the second step is removed.
    sqlx::query(
        "INSERT INTO mfa_recovery_codes (user_id, code_hash) VALUES ($1, decode(repeat('00', 32), 'hex'))",
    )
    .bind(sam)
    .execute(state.store.pool())
    .await?;
    let r = noc
        .send("POST", &format!("{path}/second-step/reset"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM mfa_recovery_codes WHERE user_id = $1")
        .bind(sam)
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(left, 0);

    // Disabled, they cannot sign in.
    let r = noc
        .send(
            "PUT",
            &path,
            Some(json!({"display_name": "Sam R.", "email": "", "disabled": true})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["disabled"], true);
    assert_eq!(r.body["display_name"], "Sam R.");
    let r = s
        .send(
            "POST",
            "/api/v2/auth/sign-in",
            Some(json!({"username": "sam", "password": "another long passphrase"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert_eq!(r.body["error"]["code"], "account_disabled");

    // One's own account is changed on the profile page.
    let me = format!("/api/v2/users/{noc_id}");
    for (method, path, body) in [
        ("PUT", me.clone(), Some(json!({"disabled": true}))),
        (
            "POST",
            format!("{me}/password"),
            Some(json!({"password": "another long passphrase"})),
        ),
        ("POST", format!("{me}/second-step/reset"), None),
    ] {
        let r = noc.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::CONFLICT, "{path}: {}", r.body);
    }

    // Every change is in the audit log.
    let kinds: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT action) FROM audit_log WHERE action IN ('user.password_set', 'user.mfa_reset')",
    )
    .fetch_one(state.store.pool())
    .await?;
    assert_eq!(kinds, 2);
    Ok(())
}

/// Only accounts that are turned off can be deleted. Nothing of theirs is
/// left but the history, and the username is free again.
#[tokio::test]
async fn turned_off_accounts_can_be_deleted() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, ..) = sites(&mut noc).await?;
    let sam = account(&state, "sam").await?;
    let path = format!("/api/v2/users/{sam}");
    let r = noc
        .send(
            "PUT",
            &format!("{path}/access"),
            Some(json!({"role_ids": [2], "scope": [hq]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut s = sign_in(&state, "sam").await?;
    // API access is off for Operators until someone turns it on.
    sqlx::query("INSERT INTO role_grants (role_id, permissions, everywhere) VALUES (2, '{api.use}', true)")
        .execute(state.store.pool())
        .await?;
    s.id("POST", "/api/v2/tokens", json!({"name": "script"})).await?;

    let r = noc.send("DELETE", &path, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = noc.send("PUT", &path, Some(json!({"disabled": true}))).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // As if they had made the first account and left setup halfway.
    sqlx::query(
        "INSERT INTO first_run (id, admin_user_id, account_created_at) VALUES (1, $1, now())
         ON CONFLICT (id) DO UPDATE SET admin_user_id = $1, account_created_at = now(), completed_at = NULL",
    )
    .bind(sam)
    .execute(state.store.pool())
    .await?;
    let r = noc.send("DELETE", &path, None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let r = noc.send("GET", "/api/v2/setup", None).await?;
    assert_eq!(r.body["step"], "done", "{}", r.body);

    let users = noc.send("GET", "/api/v2/users", None).await?;
    assert!(!users.ids().contains(&sam), "{}", users.body);
    let r = noc.send("DELETE", &path, None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM api_tokens WHERE user_id = $1)
              + (SELECT count(*) FROM sessions WHERE user_id = $1)
              + (SELECT count(*) FROM user_roles WHERE user_id = $1)",
    )
    .bind(sam)
    .fetch_one(state.store.pool())
    .await?;
    assert_eq!(left, 0);

    // The log still names them, as who did something and as whom it was
    // done to, and its chain is whole.
    let r = noc.send("GET", "/api/v2/audit?kind=people", None).await?;
    let rows = r.body.as_array().cloned().unwrap_or_default();
    let named = |action: &str, key: &str| rows.iter().any(|e| e["action"] == action && e[key] == "sam");
    assert!(named("api_token.create", "actor"), "{}", r.body);
    assert!(named("user_access.update", "target_name"), "{}", r.body);
    assert!(named("user.delete", "target_name"), "{}", r.body);
    let r = noc.send("POST", "/api/v2/audit/verify", None).await?;
    assert_eq!(r.body["intact"], true, "{}", r.body);

    // Someone new can have the username, and has nothing of the old one.
    let again = account(&state, "sam").await?;
    assert_ne!(again, sam);
    let r = noc.send("GET", "/api/v2/users", None).await?;
    let new = r
        .body
        .as_array()
        .and_then(|a| a.iter().find(|u| u["id"] == again))
        .cloned()
        .unwrap_or_default();
    assert_eq!(new["roles"][0]["id"], 3, "{new}");
    assert_eq!(new["scope"], json!([]), "{new}");
    Ok(())
}

/// A user manager for one site cannot take over someone above them.
#[tokio::test]
async fn user_managers_cannot_take_over_accounts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let (hq, annex, ..) = sites(&mut noc).await?;
    let lead = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Site lead", "permissions": ["users.manage", "inventory.edit"]}),
        )
        .await?;
    let mut made = Vec::new();
    for (name, role, scope) in [("lead", lead, annex), ("local", 3, annex), ("elsewhere", 3, hq)] {
        let id = account(&state, name).await?;
        let r = noc
            .send(
                "PUT",
                &format!("/api/v2/users/{id}/access"),
                Some(json!({"role_id": role, "scope": [scope]})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        made.push(id);
    }
    let mut l = sign_in(&state, "lead").await?;
    for (id, ok) in [(made[1], true), (made[2], false), (noc_id, false)] {
        let user = format!("/api/v2/users/{id}");
        for (method, path, body) in [
            ("PUT", user.clone(), Some(json!({"display_name": "x"}))),
            ("POST", format!("{user}/second-step/reset"), None),
            (
                "POST",
                format!("{user}/password"),
                Some(json!({"password": "another long passphrase"})),
            ),
        ] {
            let r = l.send(method, &path, body).await?;
            if ok {
                assert!(r.status.is_success(), "{path}: {}", r.body);
            } else {
                assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}: {}", r.body);
            }
        }
    }
    sqlx::query("UPDATE users SET disabled = true WHERE id = ANY($1)")
        .bind(&made[1..])
        .execute(state.store.pool())
        .await?;
    for (id, status) in [
        (made[1], StatusCode::NO_CONTENT),
        (made[2], StatusCode::FORBIDDEN),
        (noc_id, StatusCode::FORBIDDEN),
    ] {
        let r = l.send("DELETE", &format!("/api/v2/users/{id}"), None).await?;
        assert_eq!(r.status, status, "{id}: {}", r.body);
    }
    let r = l
        .send(
            "POST",
            "/api/v2/users",
            Some(json!({"username": "boss", "password": PASSWORD, "role_ids": [1]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn invitations_carry_a_role_and_scope() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, _, annex_host) = sites(&mut noc).await?;

    let id = noc
        .id(
            "POST",
            "/api/v2/users/invitations",
            json!({"username": "jsmith", "display_name": "J Smith", "email": "jsmith@example.org",
                   "role_id": 2, "scope": [annex]}),
        )
        .await?;
    let list = noc.send("GET", "/api/v2/users/invitations", None).await?;
    assert_eq!(list.ids(), vec![id]);
    assert_eq!(list.body[0]["roles"][0]["name"], "Operator");
    assert_eq!(list.body[0]["scope"][0]["path"], "Annex");

    // A folder someone is invited to cannot be deleted either.
    let r = noc
        .send("DELETE", &format!("/api/v2/folders/{annex}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    let token = {
        let mail = outbox.lock().map_err(|_| anyhow!("poisoned"))?;
        let body = &mail.last().ok_or_else(|| anyhow!("no email"))?.body;
        let start = body.find("#token=").ok_or_else(|| anyhow!("no link"))? + 7;
        body[start..]
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let mut anon = Client {
        state: state.clone(),
        cookie: String::new(),
    };
    let r = anon
        .send(
            "POST",
            "/api/v2/auth/invitation/accept",
            Some(json!({"token": token, "password": PASSWORD})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);

    let mut j = sign_in(&state, "jsmith").await?;
    let me = j.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["roles"][0]["name"], "Operator");
    assert_eq!(
        j.send("GET", "/api/v2/hosts", None).await?.ids(),
        vec![annex_host]
    );

    // Revoking: a second invitation, then gone.
    let id = noc
        .id(
            "POST",
            "/api/v2/users/invitations",
            json!({"username": "kdoe", "display_name": "", "email": "kdoe@example.org", "role_id": 3}),
        )
        .await?;
    let r = noc
        .send("DELETE", &format!("/api/v2/users/invitations/{id}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let r = noc
        .send("DELETE", &format!("/api/v2/users/invitations/{id}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);

    let users = noc.send("GET", "/api/v2/users", None).await?;
    assert_eq!(users.status, StatusCode::OK);
    let names: Vec<_> = users
        .body
        .as_array()
        .map(|a| {
            a.iter()
                .map(|u| (u["username"].clone(), u["roles"][0]["name"].clone()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        names,
        vec![
            (json!("jsmith"), json!("Operator")),
            (json!("noc"), json!("Administrator"))
        ]
    );
    Ok(())
}

#[tokio::test]
async fn only_user_managers_manage_users() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    admin(&state).await?;
    account(&state, "viewer").await?;
    let mut v = sign_in(&state, "viewer").await?;
    for (method, path, body) in [
        ("GET", "/api/v2/users", None),
        ("GET", "/api/v2/roles", None),
        ("GET", "/api/v2/permissions", None),
        ("GET", "/api/v2/users/invitations", None),
        ("POST", "/api/v2/roles", Some(json!({"name": "Mine"}))),
        ("PUT", "/api/v2/users/2/access", Some(json!({"role_id": 1}))),
    ] {
        let r = v.send(method, path, body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    Ok(())
}

/// The settings pages: values, secrets, all or nothing, and who may change
/// what.
#[tokio::test]
async fn settings_are_changed_together_and_secrets_stay_secret() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let path = "/api/v2/settings";
    let find = |r: &Reply, key: &str| {
        r.body
            .as_array()
            .and_then(|a| a.iter().find(|s| s["key"] == key).cloned())
            .unwrap_or_default()
    };

    let r = noc.send("GET", path, None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(find(&r, "smtp.port")["value"], 587);
    assert_eq!(find(&r, "smtp.port")["max"], 65_535);
    assert_eq!(find(&r, "smtp.password")["set"], false);

    // One wrong value: nothing is saved, and every reason is given.
    let r = noc
        .send(
            "PUT",
            path,
            Some(json!({"changes": {
                "general.server_name": "HQ monitor", "smtp.from": "nobody", "smtp.port": 0,
            }})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let fields = r.body["error"]["fields"].as_object().map(serde_json::Map::len);
    assert_eq!(fields, Some(2), "{}", r.body);
    let r = noc.send("GET", path, None).await?;
    assert_eq!(find(&r, "general.server_name")["value"], "Sentinel");

    let r = noc
        .send(
            "PUT",
            path,
            Some(json!({"changes": {
                "general.server_name": "HQ monitor", "smtp.host": "mail.example.org",
                "smtp.from": "Sentinel <sentinel@example.org>", "smtp.password": "mail secret 123",
                "look.theme": "light",
            }})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(find(&r, "smtp.password")["set"], true);
    assert!(!r.body.to_string().contains("mail secret"), "{}", r.body);
    let me = noc.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(
        me.body["server"],
        json!({"name": "HQ monitor", "theme": "light", "fun": true, "eye": true})
    );

    // The saved password is not sent to another server, or in the clear.
    for change in [
        json!({"smtp.host": "mail.example.net"}),
        json!({"smtp.security": "none"}),
    ] {
        let r = noc.send("PUT", path, Some(json!({"changes": change}))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(r.body["error"]["fields"]["smtp.password"].is_string());
    }
    // Saving the same host again is no change, and none is recorded.
    let count = "SELECT count(*) FROM config_changes WHERE object_type = 'setting'";
    let before: i64 = sqlx::query_scalar(count).fetch_one(state.store.pool()).await?;
    let r = noc
        .send(
            "PUT",
            path,
            Some(json!({"changes": {"smtp.host": "mail.example.org"}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let after: i64 = sqlx::query_scalar(count).fetch_one(state.store.pool()).await?;
    assert_eq!(before, after);
    // Empty goes back to the default.
    let r = noc
        .send(
            "PUT",
            path,
            Some(json!({"changes": {"smtp.host": "", "smtp.password": null, "general.server_name": " "}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(find(&r, "smtp.host")["value"], Value::Null);
    assert_eq!(find(&r, "smtp.password")["set"], false);
    assert_eq!(find(&r, "general.server_name")["value"], "Sentinel");

    let r = noc
        .send(
            "POST",
            "/api/v2/settings/test-mail",
            Some(json!({"to": "noc@example.org"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    assert_eq!(outbox.lock().map(|o| o.len()).unwrap_or_default(), 1);

    // Someone who only manages settings cannot redirect reset links.
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Settings", "permissions": ["settings.manage"]}),
        )
        .await?;
    let id = account(&state, "helper").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{id}/access"),
            Some(json!({"role_id": role})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut h = sign_in(&state, "helper").await?;
    let r = h.send("GET", path, None).await?;
    assert_eq!(find(&r, "smtp.host")["editable"], false);
    assert_eq!(find(&r, "retention.metrics_raw_days")["editable"], true);
    for (change, status) in [
        (json!({"smtp.host": "mail.example.net"}), StatusCode::FORBIDDEN),
        (
            json!({"general.external_url": "https://other.example.net"}),
            StatusCode::FORBIDDEN,
        ),
        (json!({"retention.metrics_raw_days": 14}), StatusCode::OK),
        (json!({"no.such": 1}), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let r = h.send("PUT", path, Some(json!({"changes": change}))).await?;
        assert_eq!(r.status, status, "{change}: {}", r.body);
    }
    let r = h
        .send(
            "POST",
            "/api/v2/settings/test-mail",
            Some(json!({"to": "a@example.org"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

/// The audit log: names, filters, pages, export and who may read it.
#[tokio::test]
async fn the_audit_log_can_be_read_and_checked() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, annex, hq_host, _) = sites(&mut noc).await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{hq_host}"),
            Some(json!({"name": "core-sw-01b", "address": "10.20.0.2"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    let r = noc.send("GET", "/api/v2/audit", None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let first = &r.body[0];
    assert_eq!(first["action"], "host.update");
    assert_eq!(first["actor"], "noc");
    assert_eq!(first["target_name"], "core-sw-01b");
    assert_eq!(first["source_ip"], "10.20.1.50");
    let renamed = first["diff"].as_array().is_some_and(|d| {
        d.iter()
            .any(|c| c["path"] == "name" && c["before"] == "core-sw-01")
    });
    assert!(renamed, "{first}");

    // Ids come with the names they had then, also after a rename or once
    // they are gone; a folder's setting says which folder.
    let made = noc
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"name": "Closet", "parent_id": hq})),
        )
        .await?;
    let closet = made.body["id"].as_i64().context("folder id")?;
    let folder = format!("/api/v2/folders/{closet}");
    let setting = format!("{folder}/settings/check.max_attempts");
    let r = noc.send("PUT", &setting, Some(json!({"value": 2}))).await?;
    assert!(r.status.is_success(), "{}", r.body);
    let cond =
        json!([{"kind": "folder", "folder_id": closet}, {"kind": "tag", "group_id": 4, "choice_id": hq}]);
    let r = noc
        .send(
            "POST",
            "/api/v2/rule-sets/checking.intervals/rules",
            Some(json!({"conditions": cond, "settings": {"check.max_attempts": 4}})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    let rule = r.body["id"].as_i64().context("rule id")?;
    for (method, path, body) in [
        ("DELETE", format!("/api/v2/rules/{rule}"), None),
        (
            "PUT",
            folder.clone(),
            Some(json!({"name": "Attic", "parent_id": hq})),
        ),
        ("DELETE", folder.clone(), None),
    ] {
        let r = noc.send(method, &path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {}", r.body);
    }
    let r = noc.send("GET", "/api/v2/audit?kind=organizing", None).await?;
    let entry = |action: &str| {
        r.body
            .as_array()
            .and_then(|a| a.iter().find(|e| e["action"] == action))
            .cloned()
            .unwrap_or_default()
    };
    let created = entry("rule.create");
    assert_eq!(
        created["names"][format!("folder:{closet}")],
        "Closet",
        "{created}"
    );
    assert_eq!(created["names"]["tag_group:4"], "Site", "{created}");
    assert_eq!(created["names"][format!("tag_choice:4:{hq}")], "HQ", "{created}");
    assert_eq!(created["target_name"], "checking.intervals");
    let set = entry("folder_setting.create");
    assert_eq!(set["target_name"], "check.max_attempts on Attic", "{set}");

    let r = noc.send("GET", "/api/v2/audit", None).await?;
    let all = r.body.as_array().map_or(0, Vec::len);

    // Pages follow each other without gaps.
    let mut seen = 0;
    let mut before = String::new();
    loop {
        let r = noc
            .send("GET", &format!("/api/v2/audit?limit=4{before}"), None)
            .await?;
        let rows = r.body.as_array().cloned().unwrap_or_default();
        let Some(last) = rows.last() else { break };
        seen += rows.len();
        before = format!("&before={}", last["seq"]);
    }
    assert_eq!(seen, all);

    for (query, some) in [
        ("kind=sign_in", true),
        ("kind=organizing&search=annex", true),
        ("kind=hosts&search=annex-only", false),
        ("search=10.20.1.50", true),
        ("search=100%25", false),
        ("refused=true", false),
        ("hours=1", true),
    ] {
        let r = noc.send("GET", &format!("/api/v2/audit?{query}"), None).await?;
        assert_eq!(r.status, StatusCode::OK, "{query}: {}", r.body);
        assert_eq!(
            r.body.as_array().is_some_and(|a| !a.is_empty()),
            some,
            "{query}: {}",
            r.body
        );
    }
    let r = noc.send("GET", "/api/v2/audit?kind=nope", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);

    // A download is an event itself.
    let r = noc.send("GET", "/api/v2/audit/export.csv", None).await?;
    assert_eq!(r.status, StatusCode::OK);
    let r = noc.send("GET", "/api/v2/audit?limit=1", None).await?;
    assert_eq!(r.body[0]["action"], "audit.export");

    let r = noc.send("POST", "/api/v2/audit/verify", None).await?;
    assert_eq!(r.body["intact"], true, "{}", r.body);
    assert_eq!(r.body["entries"].as_i64(), i64::try_from(all + 1).ok());

    // It takes the permission, everywhere: the log is about all sites.
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Auditor", "permissions": ["audit.view"]}),
        )
        .await?;
    let id = account(&state, "auditor").await?;
    for (body, status) in [
        (json!({"role_id": 3}), StatusCode::FORBIDDEN),
        (json!({"role_id": role, "scope": [annex]}), StatusCode::FORBIDDEN),
        (json!({"role_id": role}), StatusCode::OK),
    ] {
        let r = noc
            .send("PUT", &format!("/api/v2/users/{id}/access"), Some(body.clone()))
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let mut a = sign_in(&state, "auditor").await?;
        for (method, path) in [
            ("GET", "/api/v2/audit"),
            ("GET", "/api/v2/audit/export.csv"),
            ("POST", "/api/v2/audit/verify"),
        ] {
            let r = a.send(method, path, None).await?;
            assert_eq!(r.status, status, "{body} {path}: {}", r.body);
        }
    }
    let _ = hq;
    Ok(())
}

/// Whether an account needs a second step is up to an administrator.
#[tokio::test]
async fn the_second_step_can_be_turned_off_per_person() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let ann = account(&state, "ann").await?;
    let next = async |name: &str| -> Result<Value> {
        let mut c = Client {
            state: state.clone(),
            cookie: String::new(),
        };
        let body = json!({"username": name, "password": PASSWORD});
        Ok(c.send("POST", "/api/v2/auth/sign-in", Some(body)).await?.body["next"].clone())
    };
    assert_eq!(next("ann").await?, "mfa_setup");

    let mut a = sign_in(&state, "ann").await?;
    let path = format!("/api/v2/users/{ann}");
    let off = json!({"second_step_required": false});
    let r = a.send("PUT", &path, Some(off.clone())).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = noc.send("PUT", &path, Some(off.clone())).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["second_step_required"], false);
    assert_eq!(next("ann").await?, "done");

    // Left out, it stays as it is.
    let r = noc
        .send("PUT", &path, Some(json!({"display_name": "Ann"})))
        .await?;
    assert_eq!(r.body["second_step_required"], false, "{}", r.body);
    let r = noc
        .send("PUT", &path, Some(json!({"second_step_required": true})))
        .await?;
    assert_eq!(r.body["second_step_required"], true, "{}", r.body);
    assert_eq!(next("ann").await?, "mfa_setup");

    // One's own too.
    let r = noc
        .send("PUT", &format!("/api/v2/users/{noc_id}"), Some(off.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // An account from Microsoft has its own rules.
    sqlx::query("UPDATE users SET source = 'entra', password_hash = NULL, external_id = 'x' WHERE id = $1")
        .bind(ann)
        .execute(state.store.pool())
        .await?;
    let r = noc
        .send(
            "PUT",
            &path,
            Some(json!({"display_name": "", "second_step_required": false})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    Ok(())
}
