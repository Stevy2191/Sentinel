//! HTTP tests for API tokens (task B8), against a test database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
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

/// A signed-in user, or a script with a token.
struct Client {
    state: AppState,
    cookie: String,
    bearer: Option<String>,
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
        if let Some(t) = &self.bearer {
            b = b.header(header::AUTHORIZATION, t);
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
        bearer: None,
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

/// A script using `token`.
fn script(state: &AppState, token: &str) -> Client {
    Client {
        state: state.clone(),
        cookie: String::new(),
        bearer: Some(format!("Bearer {token}")),
    }
}

/// Makes a token; returns (id, secret).
async fn token(c: &mut Client, name: &str, scope: &str) -> Result<(i64, String)> {
    let r = c
        .send(
            "POST",
            "/api/v2/tokens",
            Some(json!({"name": name, "scope": scope})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let secret = r.body["token"]
        .as_str()
        .ok_or_else(|| anyhow!("no token"))?
        .to_owned();
    Ok((r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))?, secret))
}

#[tokio::test]
async fn tokens_act_for_their_owner_within_their_scope() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, _, hq_host, _) = sites(&mut noc).await?;

    // Made only after a recent second step, shown once.
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 day'")
        .execute(state.store.pool())
        .await?;
    let r = noc
        .send(
            "POST",
            "/api/v2/tokens",
            Some(json!({"name": "late", "scope": "read"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert_eq!(r.body["error"]["code"], "mfa_step_up_required");
    sqlx::query("UPDATE sessions SET mfa_at = now()")
        .execute(state.store.pool())
        .await?;
    let (read_id, read) = token(&mut noc, "inventory export", "read").await?;
    assert!(read.starts_with("sntl_") && read.len() == 48, "{read}");
    let list = noc.send("GET", "/api/v2/tokens", None).await?;
    assert_eq!(list.ids(), vec![read_id]);
    assert_eq!(list.body[0]["prefix"], read[..9]);
    assert!(list.body[0].get("token").is_none() && !list.body.to_string().contains(&read));
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM api_tokens WHERE token_hash = sha256($1::bytea)")
            .bind(read.as_bytes())
            .fetch_one(state.store.pool())
            .await?;
    assert_eq!(stored, 1);

    // A read token reads, and changes nothing.
    let mut r_script = script(&state, &read);
    assert_eq!(r_script.send("GET", "/api/v2/hosts", None).await?.ids().len(), 2);
    for (method, path, body) in [
        (
            "PUT",
            format!("/api/v2/hosts/{hq_host}"),
            json!({"name": "x", "address": "10.20.0.2"}),
        ),
        (
            "POST",
            "/api/v2/folders".to_owned(),
            json!({"parent_id": hq, "name": "Closet"}),
        ),
        ("DELETE", format!("/api/v2/tokens/{read_id}"), json!({})),
    ] {
        let r = r_script.send(method, &path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    let used = noc.send("GET", "/api/v2/tokens", None).await?;
    assert!(used.body[0]["last_used_at"].is_string(), "{}", used.body);
    assert_eq!(used.body[0]["last_used_ip"], "10.20.1.50");

    // A write token changes inventory, recorded as the token, but cannot
    // manage users or make tokens.
    let (_, write) = token(&mut noc, "provisioning", "write").await?;
    let mut w = script(&state, &write);
    let r = w
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": hq, "name": "Closet"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let actor: (String, String) = sqlx::query_as(
        "SELECT actor_kind::text, actor_name FROM audit_log WHERE target_type = 'folder' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(state.store.pool())
    .await?;
    assert_eq!(
        actor,
        ("api_token".to_owned(), "noc (token provisioning)".to_owned())
    );
    assert_eq!(
        w.send("GET", "/api/v2/users", None).await?.status,
        StatusCode::FORBIDDEN
    );
    let r = w
        .send(
            "POST",
            "/api/v2/tokens",
            Some(json!({"name": "child", "scope": "admin"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);

    // An admin token reads users, but actions that need a person's
    // second step stay with people.
    let (_, adm) = token(&mut noc, "audit sync", "admin").await?;
    let mut a = script(&state, &adm);
    assert_eq!(a.send("GET", "/api/v2/users", None).await?.status, StatusCode::OK);
    let r = a
        .send("POST", "/api/v2/roles", Some(json!({"name": "Robots"})))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn a_token_never_does_more_than_its_owner() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, _, annex_host) = sites(&mut noc).await?;
    let ann = account(&state, "ann").await?;
    sqlx::query("UPDATE user_roles SET role_id = 1 WHERE user_id = $1")
        .bind(ann)
        .execute(state.store.pool())
        .await?;
    let mut a = sign_in(&state, "ann").await?;
    let (_, secret) = token(&mut a, "ann's script", "admin").await?;
    let mut s = script(&state, &secret);
    let closet = json!({"parent_id": annex, "name": "Closet"});
    assert_eq!(
        s.send("POST", "/api/v2/folders", Some(closet.clone()))
            .await?
            .status,
        StatusCode::CREATED
    );

    // Ann becomes an Operator limited to the Annex, and may use the API:
    // the token follows at once.
    let api = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Scripts", "permissions": ["api.use"]}),
        )
        .await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{ann}/access"),
            Some(json!({"role_ids": [2, api], "scope": [annex]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        s.send("GET", "/api/v2/hosts", None).await?.ids(),
        vec![annex_host]
    );
    let r = s
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": annex, "name": "Shelf"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    assert_eq!(
        s.send("GET", "/api/v2/users", None).await?.status,
        StatusCode::FORBIDDEN
    );

    // Without it the token waits, reading included, whatever else Ann may
    // do. With it, one who only looks may read by script.
    for (roles, status) in [
        (vec![2], StatusCode::FORBIDDEN),
        (vec![3, api], StatusCode::OK),
        (vec![3], StatusCode::FORBIDDEN),
        (vec![2, api], StatusCode::OK),
    ] {
        let r = noc
            .send(
                "PUT",
                &format!("/api/v2/users/{ann}/access"),
                Some(json!({"role_ids": roles, "scope": [annex]})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let r = s.send("GET", "/api/v2/hosts", None).await?;
        assert_eq!(r.status, status, "roles {roles:?}: {}", r.body);
    }

    // Must change password: refused until they do.
    sqlx::query("UPDATE users SET must_change_password = true WHERE id = $1")
        .bind(ann)
        .execute(state.store.pool())
        .await?;
    let r = s.send("GET", "/api/v2/hosts", None).await?;
    assert_eq!(r.body["error"]["code"], "password_change_required", "{}", r.body);
    // Disabled: the token stops working.
    sqlx::query("UPDATE users SET must_change_password = false, disabled = true WHERE id = $1")
        .bind(ann)
        .execute(state.store.pool())
        .await?;
    assert_eq!(
        s.send("GET", "/api/v2/hosts", None).await?.status,
        StatusCode::UNAUTHORIZED
    );
    Ok(())
}

#[tokio::test]
async fn bad_expired_and_revoked_tokens_are_refused() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (id, secret) = token(&mut noc, "nightly", "read").await?;

    for header in [
        "Basic bm9jOnB3".to_owned(),
        "Bearer".to_owned(),
        "Bearer sntl_not-a-real-token".to_owned(),
        format!("Bearer {}", &secret[..secret.len() - 1]),
    ] {
        let mut c = Client {
            state: state.clone(),
            cookie: String::new(),
            bearer: Some(header.clone()),
        };
        assert_eq!(
            c.send("GET", "/api/v2/hosts", None).await?.status,
            StatusCode::UNAUTHORIZED,
            "{header}"
        );
    }
    // A bad token is not rescued by a session cookie sent with it.
    let mut both = Client {
        state: state.clone(),
        cookie: noc.cookie.clone(),
        bearer: Some("Bearer sntl_wrong".to_owned()),
    };
    assert_eq!(
        both.send("GET", "/api/v2/hosts", None).await?.status,
        StatusCode::UNAUTHORIZED
    );
    // Tokens are not sessions: the account endpoints refuse them.
    let mut s = script(&state, &secret);
    assert_eq!(
        s.send("GET", "/api/v2/auth/me", None).await?.status,
        StatusCode::UNAUTHORIZED
    );

    // Lifetimes are 1 to 365 days.
    for days in [0, 366] {
        let r = noc
            .send(
                "POST",
                "/api/v2/tokens",
                Some(json!({"name": "x", "expires_in_days": days})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{days}: {}", r.body);
    }

    // Expired: refused, still listed as inactive.
    sqlx::query(
        "UPDATE api_tokens SET created_at = now() - interval '2 days', expires_at = now() - interval '1 day' WHERE id = $1",
    )
    .bind(id)
    .execute(state.store.pool())
    .await?;
    assert_eq!(
        s.send("GET", "/api/v2/hosts", None).await?.status,
        StatusCode::UNAUTHORIZED
    );
    let list = noc.send("GET", "/api/v2/tokens", None).await?;
    assert_eq!(list.body[0]["active"], false, "{}", list.body);

    // Revoked: refused and gone from the list.
    let (id2, secret2) = token(&mut noc, "weekly", "write").await?;
    let mut s2 = script(&state, &secret2);
    assert_eq!(
        s2.send("GET", "/api/v2/hosts", None).await?.status,
        StatusCode::OK
    );
    let r = s2.send("DELETE", &format!("/api/v2/tokens/{id2}"), None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    assert_eq!(
        s2.send("GET", "/api/v2/hosts", None).await?.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(
        !noc.send("GET", "/api/v2/tokens", None)
            .await?
            .ids()
            .contains(&id2)
    );
    let revoked: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'api_token.revoke'")
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(revoked, 1);
    Ok(())
}

#[tokio::test]
async fn people_manage_their_own_tokens_and_admins_everyones() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (noc_token, _) = token(&mut noc, "noc's", "read").await?;
    let op = account(&state, "operator").await?;
    sqlx::query("UPDATE user_roles SET role_id = 2 WHERE user_id = $1")
        .bind(op)
        .execute(state.store.pool())
        .await?;
    // API access is off for Operators until someone turns it on.
    sqlx::query("INSERT INTO role_grants (role_id, permissions, everywhere) VALUES (2, '{api.use}', true)")
        .execute(state.store.pool())
        .await?;
    let mut o = sign_in(&state, "operator").await?;
    let (o_token, _) = token(&mut o, "operator's", "admin").await?;

    assert_eq!(o.send("GET", "/api/v2/tokens", None).await?.ids(), vec![o_token]);
    assert_eq!(
        o.send("GET", "/api/v2/tokens?all=true", None).await?.status,
        StatusCode::FORBIDDEN
    );
    let r = o
        .send("DELETE", &format!("/api/v2/tokens/{noc_token}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);

    let all = noc.send("GET", "/api/v2/tokens?all=true", None).await?;
    assert_eq!(all.ids(), vec![o_token, noc_token]);
    assert_eq!(all.body[0]["username"], "operator");
    let r = noc
        .send("DELETE", &format!("/api/v2/tokens/{o_token}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);

    // At most 25 working tokens each.
    for n in 1..25 {
        token(&mut noc, &format!("t{n}"), "read").await?;
    }
    let r = noc
        .send("POST", "/api/v2/tokens", Some(json!({"name": "one too many"})))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn tokens_need_the_api_permission() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let me = noc.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["tokens"], true, "{}", me.body);

    // An Operator, and someone who may do about everything else.
    let lead = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Lead", "permissions": ["inventory.edit", "problems.act", "users.manage", "settings.manage"]}),
        )
        .await?;
    for (name, role) in [("viewer", 3), ("operator", 2), ("lead", lead)] {
        let id = account(&state, name).await?;
        sqlx::query("UPDATE user_roles SET role_id = $2 WHERE user_id = $1")
            .bind(id)
            .bind(role)
            .execute(state.store.pool())
            .await?;
        let mut c = sign_in(&state, name).await?;
        let me = c.send("GET", "/api/v2/auth/me", None).await?;
        assert_eq!(me.body["access"]["tokens"], false, "{}", me.body);
        let r = c
            .send("POST", "/api/v2/tokens", Some(json!({"name": "mine"})))
            .await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{name}: {}", r.body);
        assert_eq!(r.body["error"]["code"], "forbidden", "{name}");
    }
    let made: i64 = sqlx::query_scalar("SELECT count(*) FROM api_tokens")
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(made, 0);
    Ok(())
}
