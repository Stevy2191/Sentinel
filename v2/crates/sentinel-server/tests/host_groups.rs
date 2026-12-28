//! HTTP tests for host groups (task C4), against a test database (they skip
//! without one; see `scripts/test-db.sh`).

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

/// Member host names of a group.
async fn members(c: &mut Client, group: i64) -> Result<Vec<String>> {
    let r = c
        .send("GET", &format!("/api/v2/host-groups/{group}/members"), None)
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    Ok(r.body
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

#[tokio::test]
async fn members_follow_conditions_and_picks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, annex, hq_host, annex_host) = sites(&mut noc).await?;
    let closet = noc
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": hq, "name": "Closet 2"}),
        )
        .await?;
    let access = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": closet, "name": "access-sw-07", "address": "10.20.0.7"}),
        )
        .await?;
    let crit = group(&mut noc, "Criticality").await?;
    let crit_id = crit["id"].as_i64().unwrap_or(-1);
    noc.send(
        "PUT",
        &format!("/api/v2/hosts/{annex_host}/tags/{crit_id}"),
        Some(json!({"choice_id": choice(&crit, "critical")})),
    )
    .await?;
    noc.send(
        "PUT",
        &format!("/api/v2/hosts/{access}/labels"),
        Some(json!({"labels": [{"key": "app", "value": "badge"}]})),
    )
    .await?;

    // HQ and below, or critical anywhere? No: different things must all
    // match. HQ (with subfolders) only:
    let hq_group = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "HQ gear", "conditions": [{"kind": "folder", "folder_id": hq}]}),
        )
        .await?;
    assert_eq!(
        members(&mut noc, hq_group).await?,
        vec!["access-sw-07", "core-sw-01"]
    );
    // HQ itself only, plus a host picked by hand.
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/host-groups/{hq_group}"),
            Some(json!({"name": "HQ gear",
                "conditions": [{"kind": "folder", "folder_id": hq, "subfolders": false}],
                "hosts": [annex_host]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["members"], 2);
    assert_eq!(r.body["hosts"], json!([annex_host]));
    assert_eq!(r.body["conditions"][0]["folder"], "All hosts / HQ");
    let m = noc
        .send("GET", &format!("/api/v2/host-groups/{hq_group}/members"), None)
        .await?
        .body;
    assert_eq!(
        m,
        json!([
            {"id": annex_host, "name": "annex-sw-01", "matched": false, "picked": true},
            {"id": hq_host, "name": "core-sw-01", "matched": true, "picked": false}
        ])
    );

    // Tags: critical at either site; Site: Annex; labels.
    let site = group(&mut noc, "Site").await?;
    let critical = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Critical", "conditions": [
                {"kind": "tag", "group_id": crit_id, "choice_id": choice(&crit, "critical")},
                {"kind": "tag", "group_id": site["id"], "choice_id": annex},
                {"kind": "tag", "group_id": site["id"], "choice_id": hq}]}),
        )
        .await?;
    assert_eq!(members(&mut noc, critical).await?, vec!["annex-sw-01"]);
    let badges = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Badge readers", "conditions": [{"kind": "label", "key": "APP", "value": "badge"}]}),
        )
        .await?;
    assert_eq!(members(&mut noc, badges).await?, vec!["access-sw-07"]);
    // Membership follows changes: the label goes, so does the host.
    noc.send(
        "PUT",
        &format!("/api/v2/hosts/{access}/labels"),
        Some(json!({"labels": []})),
    )
    .await?;
    assert!(members(&mut noc, badges).await?.is_empty());
    let mine = noc
        .send("GET", &format!("/api/v2/hosts/{annex_host}/groups"), None)
        .await?
        .body;
    assert_eq!(
        mine,
        json!([{"id": critical, "name": "Critical"}, {"id": hq_group, "name": "HQ gear"}])
    );

    // Checks.
    for (body, status) in [
        (json!({"name": "hq GEAR"}), StatusCode::CONFLICT),
        (json!({"name": ""}), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({"name": "x", "conditions": [{"kind": "folder", "folder_id": 999_999}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"name": "x", "conditions": [{"kind": "tag", "group_id": crit_id, "choice_id": annex}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"name": "x", "conditions": [{"kind": "label", "key": "two words"}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"name": "x", "hosts": [999_999]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let r = noc.send("POST", "/api/v2/host-groups", Some(body)).await?;
        assert_eq!(r.status, status, "{}", r.body);
    }

    // What a group matches on cannot be deleted under it.
    noc.send(
        "POST",
        &format!("/api/v2/hosts/{access}/move"),
        Some(json!({"folder_id": hq})),
    )
    .await?;
    let r = noc
        .send("DELETE", &format!("/api/v2/folders/{closet}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    noc.send(
        "POST",
        &format!("/api/v2/hosts/{annex_host}/move"),
        Some(json!({"folder_id": hq})),
    )
    .await?;
    let r = noc
        .send("DELETE", &format!("/api/v2/folders/{annex}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(r.body.to_string().contains("Critical"), "{}", r.body);
    let choices: Vec<Value> = crit["choices"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|c| c["name"] != "critical")
                .map(|c| json!({"id": c["id"], "name": c["name"]}))
                .collect()
        })
        .unwrap_or_default();
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/tags/groups/{crit_id}"),
            Some(json!({"name": "Criticality", "choices": choices})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    let r = noc
        .send("DELETE", &format!("/api/v2/host-groups/{critical}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let r = noc
        .send("DELETE", &format!("/api/v2/folders/{annex}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let r = noc
        .send("GET", &format!("/api/v2/host-groups/{critical}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn scoped_people_see_their_members_and_cannot_change_groups() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, _, hq_host, annex_host) = sites(&mut noc).await?;
    let both = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Switches", "conditions": [{"kind": "folder", "folder_id": 1}]}),
        )
        .await?;
    let lead_role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Site lead", "permissions": ["inventory.edit"]}),
        )
        .await?;
    let lead = account(&state, "lead").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{lead}/access"),
            Some(json!({"role_id": lead_role, "scope": [hq]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut l = sign_in(&state, "lead").await?;
    let g = l
        .send("GET", &format!("/api/v2/host-groups/{both}"), None)
        .await?
        .body;
    assert_eq!(g["members"], 1);
    assert_eq!(g["conditions"][0]["folder"], Value::Null);
    assert_eq!(members(&mut l, both).await?, vec!["core-sw-01"]);
    assert_eq!(
        l.send("GET", &format!("/api/v2/hosts/{hq_host}/groups"), None)
            .await?
            .body,
        json!([{"id": both, "name": "Switches"}])
    );
    let r = l
        .send("GET", &format!("/api/v2/hosts/{annex_host}/groups"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    // Groups span sites: changes need access to every site.
    for (method, path, body) in [
        (
            "POST",
            "/api/v2/host-groups".to_owned(),
            Some(json!({"name": "Mine"})),
        ),
        (
            "PUT",
            format!("/api/v2/host-groups/{both}"),
            Some(json!({"name": "Mine"})),
        ),
        ("DELETE", format!("/api/v2/host-groups/{both}"), None),
    ] {
        let r = l.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    Ok(())
}
