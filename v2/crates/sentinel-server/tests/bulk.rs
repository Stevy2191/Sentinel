//! HTTP tests for bulk edit with preview and Clone host (task C6),
//! against a test database (they skip without one; see `scripts/test-db.sh`).

use std::collections::BTreeMap;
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

fn by_key(group: &Value, key: &str) -> i64 {
    group["choices"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["built_in"] == key))
        .and_then(|c| c["id"].as_i64())
        .unwrap_or(-1)
}

/// The changes listed for one host in a preview, by field.
fn changes_of(preview: &Value, host: &str) -> Value {
    preview["hosts"]
        .as_array()
        .and_then(|a| a.iter().find(|h| h["name"] == host))
        .map(|h| h["changes"].clone())
        .unwrap_or(Value::Null)
}

fn change<'a>(changes: &'a Value, field: &str) -> Option<&'a Value> {
    changes
        .as_array()
        .and_then(|a| a.iter().find(|c| c["field"] == field))
}

#[tokio::test]
async fn bulk_edit_shows_a_preview_then_applies_exactly_that() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, sw, annex_sw) = sites(&mut noc).await?;
    let fw = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": 1, "name": "fw-01", "address": "10.20.0.1"}),
        )
        .await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/folders/{annex}/settings/check.interval_seconds"),
            Some(json!({"value": 120})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    let env = group(&mut noc, "Environment").await?;
    let edit = json!({
        "host_ids": [sw, annex_sw, fw],
        "folder_id": annex,
        "tags": [{"group_id": env["id"], "choice_id": by_key(&env, "dr")}],
        "set_labels": [{"key": "Rack", "value": "A1"}],
        "settings": [{"key": "check.max_attempts", "value": 5}]
    });

    let preview = noc
        .send("POST", "/api/v2/hosts/bulk/preview", Some(edit.clone()))
        .await?;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    let p = preview.body;
    assert_eq!(p["applied"], false);
    assert_eq!(p["changed"], 3);
    let sw_changes = changes_of(&p, "core-sw-01");
    assert_eq!(
        change(&sw_changes, "Folder").map(|c| (c["before"].clone(), c["after"].clone())),
        Some((json!("HQ"), json!("Annex")))
    );
    // Inherited values show up too: Annex checks every 120 seconds.
    assert_eq!(
        change(&sw_changes, "Setting: check.interval_seconds").map(|c| c["after"].clone()),
        Some(json!("120 (from folder Annex)"))
    );
    assert_eq!(
        change(&sw_changes, "Tag: Site").map(|c| c["after"].clone()),
        Some(json!("Annex (from the folder)"))
    );
    assert_eq!(
        change(&sw_changes, "Label: rack").map(|c| (c["before"].clone(), c["after"].clone())),
        Some((Value::Null, json!("A1")))
    );
    assert_eq!(
        change(&sw_changes, "Setting: check.max_attempts").map(|c| c["after"].clone()),
        Some(json!("5 (set on the host)"))
    );
    // Already in Annex: no folder change for it.
    assert!(change(&changes_of(&p, "annex-sw-01"), "Folder").is_none());

    // A preview changes nothing.
    let h = noc.send("GET", &format!("/api/v2/hosts/{sw}"), None).await?.body;
    assert_eq!(h["folder_path"], json!(["HQ"]));
    let l = noc
        .send("GET", &format!("/api/v2/hosts/{sw}/labels"), None)
        .await?
        .body;
    assert_eq!(l, json!([]));

    // Applying with the preview's id does exactly that.
    let mut apply = edit.clone();
    apply["preview_id"] = p["preview_id"].clone();
    let r = noc
        .send("POST", "/api/v2/hosts/bulk/apply", Some(apply.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["applied"], true);
    assert_eq!(r.body["hosts"], p["hosts"]);
    let h = noc.send("GET", &format!("/api/v2/hosts/{sw}"), None).await?.body;
    assert_eq!(h["folder_path"], json!(["Annex"]));
    let l = noc
        .send("GET", &format!("/api/v2/hosts/{fw}/labels"), None)
        .await?
        .body;
    assert_eq!(l, json!([{"key": "rack", "value": "A1", "automatic": false}]));
    let s = noc
        .send("GET", &format!("/api/v2/hosts/{fw}/settings"), None)
        .await?
        .body;
    let attempts = s
        .as_array()
        .and_then(|a| a.iter().find(|s| s["key"] == "check.max_attempts").cloned())
        .unwrap_or_default();
    assert_eq!(
        (attempts["value"].clone(), attempts["set_here"].clone()),
        (json!(5), json!(true))
    );
    let changes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_type = 'host_bulk_edit'")
            .fetch_one(state.store.pool())
            .await?;
    assert_eq!(changes, 3);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'hosts.bulk_edit'")
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(events, 1);

    // The same preview again is stale: nothing would change now.
    let r = noc.send("POST", "/api/v2/hosts/bulk/apply", Some(apply)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // A change made between preview and apply is caught, and nothing is
    // applied.
    let edit = json!({"host_ids": [sw, fw], "remove_labels": ["rack"]});
    let p = noc
        .send("POST", "/api/v2/hosts/bulk/preview", Some(edit.clone()))
        .await?
        .body;
    assert_eq!(p["changed"], 2, "{p}");
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{fw}/labels"),
            Some(json!({"labels": [{"key": "rack", "value": "B2"}]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut apply = edit;
    apply["preview_id"] = p["preview_id"].clone();
    let r = noc.send("POST", "/api/v2/hosts/bulk/apply", Some(apply)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let l = noc
        .send("GET", &format!("/api/v2/hosts/{sw}/labels"), None)
        .await?
        .body;
    assert_eq!(l[0]["value"], "A1", "not applied: {l}");

    // Settings go back to inherited; wrong input is refused.
    let edit = json!({"host_ids": [fw], "settings": [{"key": "check.max_attempts", "value": null}]});
    let p = noc
        .send("POST", "/api/v2/hosts/bulk/preview", Some(edit))
        .await?
        .body;
    assert_eq!(
        change(&changes_of(&p, "fw-01"), "Setting: check.max_attempts").map(|c| c["after"].clone()),
        Some(json!("3 (default)"))
    );
    for (body, status) in [
        (json!({"host_ids": [fw]}), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({"host_ids": [fw], "settings": [{"key": "check.max_attempts", "value": 99}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"host_ids": [fw], "settings": [{"key": "nope", "value": 1}]}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"host_ids": [fw], "folder_id": 999_999}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"host_ids": [999_999], "folder_id": 1}),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let r = noc
            .send("POST", "/api/v2/hosts/bulk/preview", Some(body.clone()))
            .await?;
        assert_eq!(r.status, status, "{body}: {}", r.body);
    }
    Ok(())
}

#[tokio::test]
async fn clone_copies_what_people_set() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, annex, _, _) = sites(&mut noc).await?;
    let web = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({
                "folder_id": hq, "name": "web-01", "address": "10.20.0.80",
                "addresses": ["10.20.9.80"], "dns_name": "web-01.example.org",
                "check_mode": "tcp", "check_port": 443,
                "notes": "Behind the load balancer.",
                "links": [{"title": "Runbook", "url": "https://example.org/runbooks/web"}]
            }),
        )
        .await?;
    set_tag(&mut noc, web, "Role", "server").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{web}/labels"),
            Some(json!({"labels": [{"key": "app", "value": "intranet"}]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{web}/settings/check.max_attempts"),
            Some(json!({"value": 5})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    noc.send(
        "POST",
        &format!("/api/v2/hosts/{web}/state"),
        Some(json!({"state": "paused", "note": "patching"})),
    )
    .await?;

    let r = noc
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/clone"),
            Some(json!({"name": "web-02", "address": "10.20.0.81", "folder_id": annex})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let c = r.body;
    let id = c["id"].as_i64().unwrap_or_default();
    assert_eq!(c["folder_path"], json!(["Annex"]));
    assert_eq!(c["address"], "10.20.0.81");
    assert_eq!(c["addresses"], json!([]));
    assert_eq!(c["dns_name"], Value::Null);
    assert_eq!(
        (c["check_mode"].clone(), c["check_port"].clone()),
        (json!("tcp"), json!(443))
    );
    assert_eq!(c["notes"], "Behind the load balancer.");
    assert_eq!(c["links"][0]["title"], "Runbook");
    assert_eq!(c["state"], "enabled", "a clone starts enabled");
    let tags = noc
        .send("GET", &format!("/api/v2/hosts/{id}/tags"), None)
        .await?
        .body;
    let role = tags
        .as_array()
        .and_then(|a| a.iter().find(|t| t["group"] == "Role").cloned())
        .unwrap_or_default();
    assert_eq!(
        (role["choice"].clone(), role["source"]["kind"].clone()),
        (json!("server"), json!("host"))
    );
    let labels = noc
        .send("GET", &format!("/api/v2/hosts/{id}/labels"), None)
        .await?
        .body;
    assert_eq!(
        labels,
        json!([{"key": "app", "value": "intranet", "automatic": false}])
    );
    let settings = noc
        .send("GET", &format!("/api/v2/hosts/{id}/settings"), None)
        .await?
        .body;
    assert!(
        settings.as_array().is_some_and(|a| a
            .iter()
            .any(|s| s["key"] == "check.max_attempts" && s["value"] == 5 && s["set_here"] == true)),
        "{settings}"
    );
    let cloned: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'hosts.clone'")
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(cloned, 1);

    // Defaults to the source's folder; names stay unique; a TCP check
    // needs something to reach.
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/clone"),
            Some(json!({"name": "WEB-02", "address": "10.20.0.82"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/clone"),
            Some(json!({"name": "web-03"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/clone"),
            Some(json!({"name": "web-03", "dns_name": "web-03.example.org"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["folder_path"], json!(["HQ"]));
    assert_eq!(r.body["check_target"], "dns_name");
    Ok(())
}

#[tokio::test]
async fn a_clone_gets_the_services_and_triggers() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let web = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({
                "folder_id": 1, "name": "web-01", "address": "10.20.0.80",
                "links": [
                    {"title": "Console", "url": "https://10.20.0.80:8006/"},
                    {"title": "Runbook", "url": "https://example.org/runbooks/web"}],
                "services": [
                    {"name": "Console", "kind": "http", "secrets": {"password": "correct horse"},
                     "params": {"url": "https://10.20.0.80:8006/", "auth": "basic", "username": "monitor", "warn_ms": 900}},
                    {"name": "SSH", "kind": "tcp", "params": {"port": 22}},
                    {"name": "Resolver", "kind": "dns", "params": {"name": "www.example.org", "server": "10.20.0.80"}},
                    {"name": "Backup", "kind": "push", "params": {"period_seconds": 86400}},
                    {"name": "Old", "kind": "icmp"}]
            }),
        )
        .await?;
    let services = |body: Value| -> BTreeMap<String, Value> {
        body.as_array()
            .into_iter()
            .flatten()
            .map(|s| (s["name"].as_str().unwrap_or_default().to_owned(), s.clone()))
            .collect()
    };
    let path = format!("/api/v2/hosts/{web}/services");
    let old = services(noc.send("GET", &path, None).await?.body);
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/services/{}/state", old["Old"]["id"]),
            Some(json!({"state": "disabled", "note": "not needed"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{web}/settings/web.link"),
            Some(json!({"value": "https://10.20.0.80:8006"})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/triggers"),
            Some(json!({
                "service": "SSH", "name": "Slow", "severity": "high", "enabled": false,
                "expression": "last(/web-01/connect_ms) > 50", "recovery": "last(connect_ms) < 20"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);

    let clone = format!("/api/v2/hosts/{web}/clone");
    // Something to reach, or its checks would all fail.
    let r = noc.send("POST", &clone, Some(json!({"name": "web-02"}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    let r = noc
        .send(
            "POST",
            &clone,
            Some(json!({"name": "web-02", "address": "10.20.0.81"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id = r.body["id"].as_i64().unwrap_or_default();
    assert_eq!(r.body["web_link"], "https://10.20.0.81:8006/");
    assert_eq!(r.body["links"][0]["url"], "https://10.20.0.81:8006/");
    assert_eq!(r.body["links"][1]["url"], "https://example.org/runbooks/web");
    assert!(!r.body.to_string().contains("correct horse"));
    // The push check has its own address, shown now and not again.
    let answered = services(r.body["services"].clone());
    let backup = &answered["Backup"];
    let token = backup["push"]["token"].as_str().unwrap_or_default();
    let stored: Option<Vec<u8>> = sqlx::query_scalar("SELECT push_token_hash FROM services WHERE id = $1")
        .bind(backup["id"].as_i64())
        .fetch_one(state.store.pool())
        .await?;
    assert!(stored.is_some());
    assert_eq!(
        stored,
        sentinel_server::push::token_hash(token).map(|h| h.to_vec())
    );

    let new = services(
        noc.send("GET", &format!("/api/v2/hosts/{id}/services"), None)
            .await?
            .body,
    );
    assert_eq!(
        new.keys().collect::<Vec<_>>(),
        vec!["Backup", "Console", "Old", "Resolver", "SSH"]
    );
    let mut console = old["Console"]["params"].clone();
    console["url"] = json!("https://10.20.0.81:8006/");
    assert_eq!(new["Console"]["params"], console);
    assert_eq!(new["Console"]["secrets_set"], json!(["password"]));
    assert_eq!(new["SSH"]["params"], json!({"port": 22}));
    assert_eq!(
        new["Resolver"]["params"],
        json!({"name": "www.example.org", "server": "10.20.0.81"})
    );
    assert_eq!(new["Backup"]["params"], old["Backup"]["params"]);
    assert_eq!(new["Backup"]["push"]["token"], Value::Null);
    assert_eq!(new["Old"]["state"], "disabled");
    assert_eq!(new["Old"]["state_note"], "not needed");
    for name in ["Backup", "Console", "Resolver", "SSH"] {
        assert_eq!(new[name]["state"], "enabled", "{name}");
    }
    // The password was sealed again, for the copy.
    let console = new["Console"]["id"].as_i64().unwrap_or_default();
    let sealed: Value = sqlx::query_scalar("SELECT secrets FROM services WHERE id = $1")
        .bind(console)
        .fetch_one(state.store.pool())
        .await?;
    let opened = state.settings.key_ring().open_str(
        &sentinel_server::probes::secret_context(console, "password"),
        sealed["password"].as_str().unwrap_or_default(),
    )?;
    assert_eq!(secrecy::ExposeSecret::expose_secret(&opened), "correct horse");

    let triggers = noc
        .send("GET", &format!("/api/v2/hosts/{id}/triggers"), None)
        .await?
        .body;
    let t = &triggers[0];
    assert_eq!(triggers.as_array().map(Vec::len), Some(1));
    assert_eq!(
        json!([
            t["service"],
            t["name"],
            t["severity"],
            t["enabled"],
            t["expression"],
            t["recovery"]
        ]),
        json!([
            "SSH",
            "Slow",
            "high",
            false,
            "last(connect_ms) > 50",
            "last(connect_ms) < 20"
        ])
    );
    let recorded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM config_changes
         WHERE object_type = 'service' AND action = 'create' AND (after->>'host_id')::bigint = $1",
    )
    .bind(id)
    .fetch_one(state.store.pool())
    .await?;
    assert_eq!(recorded, 5);

    // With only a DNS name there is no address to ask as a DNS server: it
    // waits, instead of going on to ask the old host.
    let r = noc
        .send(
            "POST",
            &clone,
            Some(json!({"name": "web-03", "dns_name": "web-03.example.org"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let third = services(r.body["services"].clone());
    assert_eq!(third["Resolver"]["state"], "paused");
    assert_eq!(
        third["Resolver"]["state_note"],
        "Copied from another host: set the DNS server to ask, then turn it on."
    );
    assert_eq!(
        third["Console"]["params"]["url"],
        "https://web-03.example.org:8006/"
    );
    Ok(())
}

#[tokio::test]
async fn secrets_stay_with_people_who_may_edit_the_source() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, annex, _, _) = sites(&mut noc).await?;
    let web = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({
                "folder_id": hq, "name": "web-01", "address": "10.20.0.80",
                "services": [{"name": "Portal", "kind": "http", "secrets": {"password": "correct horse"},
                    "params": {"url": "/", "auth": "basic", "username": "monitor"}}]
            }),
        )
        .await?;
    let theirs = noc
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Annex hosts", "conditions": [{"kind": "folder", "folder_id": annex}]}),
        )
        .await?;
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Annex admin", "grants": [
                {"permissions": ["inventory.edit"], "everywhere": false, "host_groups": [theirs]}]}),
        )
        .await?;
    let user = account(&state, "annex").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{user}/access"),
            Some(json!({"role_ids": [role, 3]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Sent to an address of their choice, the password would be theirs.
    let r = sign_in(&state, "annex")
        .await?
        .send(
            "POST",
            &format!("/api/v2/hosts/{web}/clone"),
            Some(json!({"name": "web-02", "address": "10.20.0.81", "folder_id": annex})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let s = &r.body["services"][0];
    assert_eq!(
        (&s["secrets_set"], &s["state"]),
        (&json!([]), &json!("paused")),
        "{s}"
    );
    assert_eq!(
        s["state_note"],
        "Copied from another host: enter its sign-in secrets, then turn it on."
    );
    Ok(())
}

#[tokio::test]
async fn bulk_edit_and_clone_stay_within_your_host_groups() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, _, switch, annex_switch) = sites(&mut noc).await?;
    let server = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "srv-01", "address": "10.20.0.50"}),
        )
        .await?;
    set_tag(&mut noc, switch, "Role", "core").await?;
    set_tag(&mut noc, annex_switch, "Role", "access").await?;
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
    let role = noc
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Network admin", "grants": [
                {"permissions": ["inventory.edit"], "everywhere": false, "host_groups": [network]}]}),
        )
        .await?;
    let net = account(&state, "net").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/users/{net}/access"),
            Some(json!({"role_ids": [role, 3]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut n = sign_in(&state, "net").await?;

    // Their own hosts: fine.
    let edit = json!({"host_ids": [switch, annex_switch], "set_labels": [{"key": "stack", "value": "yes"}]});
    let p = n
        .send("POST", "/api/v2/hosts/bulk/preview", Some(edit.clone()))
        .await?;
    assert_eq!(p.status, StatusCode::OK, "{}", p.body);
    let mut apply = edit;
    apply["preview_id"] = p.body["preview_id"].clone();
    let r = n.send("POST", "/api/v2/hosts/bulk/apply", Some(apply)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // A server among them: refused.
    let edit = json!({"host_ids": [switch, server], "set_labels": [{"key": "x", "value": "y"}]});
    let r = n.send("POST", "/api/v2/hosts/bulk/preview", Some(edit)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);

    // Pulling switches out of Network devices: refused.
    let role_group = group(&mut noc, "Role").await?;
    let edit = json!({"host_ids": [switch, annex_switch], "tags": [
        {"group_id": role_group["id"], "choice_id": choice(&role_group, "server")}]});
    let r = n.send("POST", "/api/v2/hosts/bulk/preview", Some(edit)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);

    // Cloning a switch keeps the clone in their groups (its Role tag is
    // copied); cloning the server would not, and the server is not theirs.
    let r = n
        .send(
            "POST",
            &format!("/api/v2/hosts/{switch}/clone"),
            Some(json!({"name": "core-sw-02", "address": "10.20.0.3"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let r = n
        .send(
            "POST",
            &format!("/api/v2/hosts/{server}/clone"),
            Some(json!({"name": "srv-02", "address": "10.20.0.51"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let list = noc.send("GET", "/api/v2/hosts", None).await?.body;
    assert!(!list.to_string().contains("srv-02"), "rolled back");
    Ok(())
}
