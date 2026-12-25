//! HTTP tests for role grants and more than one role per person (task B9),
//! against a test database (they skip without one; see `scripts/test-db.sh`).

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

/// Group id by name.
async fn group(c: &mut Client, name: &str) -> Result<Value> {
    let r = c.send("GET", "/api/v2/tags/groups", None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body
        .as_array()
        .and_then(|a| a.iter().find(|g| g["name"] == name).cloned())
        .ok_or_else(|| anyhow!("no group {name}"))
}

fn choice(group: &Value, name: &str) -> i64 {
    group["choices"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["name"] == name))
        .and_then(|c| c["id"].as_i64())
        .unwrap_or(-1)
}

/// Sets a host's tag in a group to a choice, by names.
async fn set_tag(c: &mut Client, host: i64, group_name: &str, choice_name: &str) -> Result<()> {
    let g = group(c, group_name).await?;
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/hosts/{host}/tags/{}", g["id"]),
            Some(json!({"choice_id": choice(&g, choice_name)})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    Ok(())
}

fn labels(key: &str) -> Value {
    json!({"labels": [{"key": key, "value": "x"}]})
}

#[tokio::test]
async fn network_and_systems_admins_change_only_their_own_hosts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, _, switch, _) = sites(&mut noc).await?;
    let server = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "srv-01", "address": "10.20.0.50"}),
        )
        .await?;
    set_tag(&mut noc, switch, "Role", "core").await?;
    set_tag(&mut noc, server, "Role", "server").await?;
    let category = group(&mut noc, "Category").await?;
    let network = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Network devices", "conditions": [
                {"kind": "tag", "group_id": category["id"], "choice_id": choice(&category, "Network")}]}),
        )
        .await?;
    let servers = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Servers", "conditions": [
                {"kind": "tag", "group_id": category["id"], "choice_id": choice(&category, "Servers")}]}),
        )
        .await?;

    // Grants are checked: host groups exist; non-host permissions only
    // everywhere.
    for (grants, status) in [
        (
            json!([{"permissions": ["users.manage"], "everywhere": false, "host_groups": [network]}]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{"permissions": ["devices.configure"], "everywhere": false, "host_groups": [999_999]}]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{"permissions": ["devices.configure"], "everywhere": false, "host_groups": []}]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let r = noc
            .send(
                "POST",
                "/api/v2/roles",
                Some(json!({"name": "x", "grants": grants})),
            )
            .await?;
        assert_eq!(r.status, status, "{}", r.body);
    }
    let net_role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Network admin", "grants": [
                {"permissions": ["devices.configure", "inventory.edit"], "everywhere": false, "host_groups": [network]},
                {"permissions": ["problems.act"], "everywhere": true}]}),
        )
        .await?;
    let sys_role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Systems admin", "grants": [
                {"permissions": ["servers.act", "inventory.edit"], "everywhere": false, "host_groups": [servers]}]}),
        )
        .await?;
    let roles = noc.send("GET", "/api/v2/roles", None).await?.body;
    let net_view = roles
        .as_array()
        .and_then(|a| a.iter().find(|r| r["id"] == net_role).cloned())
        .unwrap_or_default();
    assert_eq!(
        net_view["permissions"],
        json!(["inventory.edit", "problems.act", "devices.configure"])
    );
    assert_eq!(net_view["grants"][0]["host_groups"], json!([network]));

    let net = account(&state, "net").await?;
    let sys = account(&state, "sys").await?;
    for (user, role) in [(net, net_role), (sys, sys_role)] {
        let r = noc
            .send(
                "PUT",
                &format!("/api/v2/users/{user}/access"),
                Some(json!({"role_ids": [role, 3]})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        assert_eq!(r.body["roles"].as_array().map(Vec::len), Some(2), "{}", r.body);
    }
    let mut n = sign_in(&state, "net").await?;
    let mut s = sign_in(&state, "sys").await?;
    let me = n.send("GET", "/api/v2/auth/me", None).await?.body;
    assert_eq!(
        me["access"]["grants"][0],
        json!({"permissions": ["inventory.edit", "devices.configure"], "everywhere": false, "host_groups": [network]})
    );

    // Everyone reads everything; changes only where a grant reaches.
    for c in [&mut n, &mut s] {
        for h in [switch, server] {
            let r = c.send("GET", &format!("/api/v2/hosts/{h}"), None).await?;
            assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        }
    }
    let path = |h: i64| format!("/api/v2/hosts/{h}/labels");
    assert_eq!(
        n.send("PUT", &path(switch), Some(labels("a"))).await?.status,
        StatusCode::OK
    );
    assert_eq!(
        n.send("PUT", &path(server), Some(labels("a"))).await?.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        s.send("PUT", &path(server), Some(labels("a"))).await?.status,
        StatusCode::OK
    );
    assert_eq!(
        s.send("PUT", &path(switch), Some(labels("a"))).await?.status,
        StatusCode::FORBIDDEN
    );
    let r = s.send("DELETE", &format!("/api/v2/hosts/{switch}"), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let role_group = group(&mut noc, "Role").await?;
    let r = s
        .send(
            "PUT",
            &format!("/api/v2/hosts/{switch}/tags/{}", role_group["id"]),
            Some(json!({"choice_id": choice(&role_group, "server")})),
        )
        .await?;
    assert_eq!(
        r.status,
        StatusCode::FORBIDDEN,
        "a switch cannot be pulled into Servers: {}",
        r.body
    );

    // Changes that reach many hosts need the permission everywhere.
    let r = n
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": hq, "name": "Closet"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = n
        .send("POST", "/api/v2/host-groups", Some(json!({"name": "Mine"})))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    // A new host must land in a group the person may edit.
    let r = s
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": hq, "name": "printer-01", "address": "10.20.0.80"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let list = noc.send("GET", "/api/v2/hosts", None).await?.body;
    assert!(!list.to_string().contains("printer-01"), "rolled back");

    // A host group a role uses cannot be deleted.
    let r = noc
        .send("DELETE", &format!("/api/v2/host-groups/{network}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(r.body.to_string().contains("Network admin"), "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn user_managers_give_only_grants_they_hold() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let network = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Network devices", "conditions": [{"kind": "folder", "folder_id": 1}]}),
        )
        .await?;
    let servers = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Servers", "conditions": [{"kind": "folder", "folder_id": 1}]}),
        )
        .await?;
    let lead_role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Network lead", "permissions": ["users.manage"], "grants": [
                {"permissions": ["devices.configure"], "everywhere": false, "host_groups": [network]}]}),
        )
        .await?;
    let lead = account(&state, "lead").await?;
    noc.send(
        "PUT",
        &format!("/api/v2/users/{lead}/access"),
        Some(json!({"role_ids": [lead_role]})),
    )
    .await?;
    let mut l = sign_in(&state, "lead").await?;
    let on = |groups: Value| json!({"name": "Junior", "grants": [{"permissions": ["devices.configure"], "everywhere": false, "host_groups": groups}]});
    let r = l
        .send("POST", "/api/v2/roles", Some(on(json!([network]))))
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    for body in [
        on(json!([servers])),
        on(json!([network, servers])),
        json!({"name": "Wide", "permissions": ["devices.configure"]}),
    ] {
        let r = l.send("POST", "/api/v2/roles", Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    }
    Ok(())
}

/// Whoever reads somebody's alerts sees what they may see, and can
/// acknowledge in their name.
#[tokio::test]
async fn user_managers_cannot_redirect_the_alerts_of_someone_above_them() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Desk lead", "permissions": ["users.manage"]}),
        )
        .await?;
    let lead = account(&state, "lead").await?;
    let junior = account(&state, "junior").await?;
    noc.send(
        "PUT",
        &format!("/api/v2/users/{lead}/access"),
        Some(json!({"role_ids": [role]})),
    )
    .await?;
    let mut l = sign_in(&state, "lead").await?;
    let email = l.send("GET", "/api/v2/alert-channels", None).await?.body[0]["id"].clone();
    let media = json!({"channel_id": email, "address": "lead@example.org", "min_severity": "warning"});
    let theirs = noc.id("POST", "/api/v2/media", media.clone()).await?;
    let of = |user: i64| format!("/api/v2/users/{user}/media");
    for (method, path, body) in [
        ("POST", of(noc_id), Some(media.clone())),
        ("PUT", format!("{}/{theirs}", of(noc_id)), Some(media.clone())),
        ("DELETE", format!("{}/{theirs}", of(noc_id)), None),
        ("POST", format!("{}/{theirs}/test", of(noc_id)), None),
    ] {
        let r = l.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    let r = l.send("POST", &of(junior), Some(media.clone())).await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    // Like changing the account, it needs a recent second step.
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 day'")
        .execute(state.store.pool())
        .await?;
    let r = l.send("POST", &of(junior), Some(media)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

/// What shows or changes every site at once is not for someone who is
/// limited to one, whatever their role allows.
#[tokio::test]
async fn people_limited_to_a_site_stay_out_of_what_covers_all() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, ..) = sites(&mut noc).await?;
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Site lead", "permissions": ["inventory.edit", "settings.manage", "users.manage"]}),
        )
        .await?;
    let lead = account(&state, "lead").await?;
    let access = format!("/api/v2/users/{lead}/access");
    let all = [
        ("GET", "/api/v2/config-versions"),
        ("GET", "/api/v2/config-versions/1/document"),
        ("POST", "/api/v2/config-versions/1/preview"),
        ("POST", "/api/v2/nagios/compare"),
        ("GET", "/api/v2/alert-actions"),
    ];
    for (scope, refused) in [(json!([hq]), true), (json!([]), false)] {
        let r = noc
            .send("PUT", &access, Some(json!({"role_ids": [role], "scope": scope})))
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let mut l = sign_in(&state, "lead").await?;
        for (method, path) in all {
            let r = l
                .send(method, path, (method == "POST").then(|| json!({})))
                .await?;
            assert_eq!(
                r.status == StatusCode::FORBIDDEN,
                refused,
                "{method} {path}: {}",
                r.body
            );
        }
    }
    Ok(())
}
