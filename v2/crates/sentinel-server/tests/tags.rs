//! HTTP tests for host and folder tags and Needs a look (task C3), against a test database (they skip without one; see `scripts/test-db.sh`).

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
    sqlx::query("UPDATE users SET role_id = 1 WHERE id = $1")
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

/// A host's tag in a group: (choice name, source kind).
async fn tag(c: &mut Client, host: i64, group: &str) -> Result<(Value, Value)> {
    let r = c.send("GET", &format!("/api/v2/hosts/{host}/tags"), None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let t = r
        .body
        .as_array()
        .and_then(|a| a.iter().find(|t| t["group"] == group).cloned())
        .ok_or_else(|| anyhow!("no tag {group}"))?;
    Ok((t["choice"].clone(), t["source"]["kind"].clone()))
}

#[tokio::test]
async fn tags_resolve_from_host_folder_auto_fill_and_default() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, annex, hq_host, annex_host) = sites(&mut noc).await?;

    let groups = noc.send("GET", "/api/v2/tags/groups", None).await?;
    let names: Vec<_> = groups
        .body
        .as_array()
        .map(|a| a.iter().map(|g| g["name"].clone()).collect())
        .unwrap_or_default();
    assert_eq!(
        names,
        vec![
            json!("Role"),
            json!("Criticality"),
            json!("Environment"),
            json!("Site"),
            json!("Category"),
            json!("Owner team"),
            json!("Patch group")
        ]
    );
    let site = group(&mut noc, "Site").await?;
    assert_eq!(site["read_only"], true);
    assert_eq!(site["hosts"], 2);
    assert!(
        choice(&site, "HQ") == hq && choice(&site, "Annex") == annex,
        "{site}"
    );

    // core-sw-01: a name-only Role guess waits in Needs a look; Site,
    // Criticality and Environment are there from the start.
    assert_eq!(
        tag(&mut noc, hq_host, "Site").await?,
        (json!("HQ"), json!("site"))
    );
    assert_eq!(
        tag(&mut noc, hq_host, "Criticality").await?,
        (json!("normal"), json!("default"))
    );
    assert_eq!(tag(&mut noc, hq_host, "Role").await?, (Value::Null, Value::Null));
    let look = noc.send("GET", "/api/v2/tags/needs-a-look", None).await?;
    let guesses: Vec<_> = look
        .body
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| (s["host"].clone(), s["group"].clone(), s["choice"].clone()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        guesses,
        vec![
            (json!("core-sw-01"), json!("Role"), json!("core")),
            (json!("annex-sw-01"), json!("Role"), json!("access"))
        ]
    );
    assert_eq!(group(&mut noc, "Role").await?["to_check"], 2);

    // Accepting sets Role; Category and Criticality follow automatically.
    let role = group(&mut noc, "Role").await?;
    let r = noc
        .send(
            "POST",
            "/api/v2/tags/needs-a-look/accept",
            Some(json!({"items": [{"host_id": hq_host, "group_id": role["id"]}]})),
        )
        .await?;
    assert_eq!(r.body["accepted"], 1, "{}", r.body);
    assert_eq!(
        tag(&mut noc, hq_host, "Role").await?,
        (json!("core"), json!("host"))
    );
    assert_eq!(
        tag(&mut noc, hq_host, "Category").await?,
        (json!("Network"), json!("automatic"))
    );
    assert_eq!(
        tag(&mut noc, hq_host, "Criticality").await?,
        (json!("high"), json!("automatic"))
    );

    // A person beats everything; clearing goes back to the automatic value.
    let crit = group(&mut noc, "Criticality").await?;
    let path = format!("/api/v2/hosts/{hq_host}/tags/{}", crit["id"]);
    let r = noc
        .send(
            "PUT",
            &path,
            Some(json!({"choice_id": choice(&crit, "critical")})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        tag(&mut noc, hq_host, "Criticality").await?,
        (json!("critical"), json!("host"))
    );
    noc.send("DELETE", &path, None).await?;
    assert_eq!(
        tag(&mut noc, hq_host, "Criticality").await?,
        (json!("high"), json!("automatic"))
    );

    // A folder tag flows down and beats auto-fill and defaults.
    let env = group(&mut noc, "Environment").await?;
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/folders/{hq}/tags/{}", env["id"]),
            Some(json!({"choice_id": choice(&env, "DR")})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body[0]["choice"], "DR");
    let (value, kind) = tag(&mut noc, hq_host, "Environment").await?;
    assert_eq!((value, kind), (json!("DR"), json!("folder")));
    assert_eq!(
        tag(&mut noc, annex_host, "Environment").await?,
        (json!("production"), json!("default"))
    );

    // Site comes from the folder only.
    let r = noc
        .send(
            "PUT",
            &format!("/api/v2/hosts/{hq_host}/tags/{}", site["id"]),
            Some(json!({"choice_id": annex})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn needs_a_look_guesses_can_be_dismissed_and_are_scoped() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, _, _) = sites(&mut noc).await?;
    let vm = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": annex, "name": "vm-test-app01", "address": "10.20.8.30"}),
        )
        .await?;
    let env = group(&mut noc, "Environment").await?;
    let look = noc.send("GET", "/api/v2/tags/needs-a-look", None).await?;
    let mine: Vec<_> = look
        .body
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|s| s["host_id"] == vm)
                .map(|s| (s["group"].clone(), s["reason"].clone()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        mine,
        vec![
            (json!("Role"), json!("guessed from the name only")),
            (json!("Environment"), json!("\"test\" in the name only"))
        ]
    );
    // Dismissed: not made again when the host is saved.
    let r = noc
        .send(
            "DELETE",
            &format!("/api/v2/tags/needs-a-look/{vm}/{}", env["id"]),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    noc.send(
        "PUT",
        &format!("/api/v2/hosts/{vm}"),
        Some(json!({"name": "vm-test-app01", "address": "10.20.8.31"})),
    )
    .await?;
    let look = noc.send("GET", "/api/v2/tags/needs-a-look", None).await?;
    assert!(
        !look.body.to_string().contains("\"test\\\" in the name"),
        "{}",
        look.body
    );

    // Someone limited to HQ sees none of the Annex guesses or tags.
    let hq_only = noc
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "Depot", "site": {}}),
        )
        .await?;
    let tech = account(&state, "tech").await?;
    noc.send(
        "PUT",
        &format!("/api/v2/users/{tech}/access"),
        Some(json!({"role_id": 2, "scope": [hq_only]})),
    )
    .await?;
    let mut t = sign_in(&state, "tech").await?;
    assert_eq!(
        t.send("GET", "/api/v2/tags/needs-a-look", None).await?.body,
        json!([])
    );
    assert_eq!(
        t.send("GET", &format!("/api/v2/hosts/{vm}/tags"), None)
            .await?
            .status,
        StatusCode::NOT_FOUND
    );
    let r = t
        .send(
            "POST",
            "/api/v2/tags/needs-a-look/accept",
            Some(json!({"items": [{"host_id": vm, "group_id": 1}]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let role = t.send("GET", "/api/v2/tags/groups", None).await?;
    assert_eq!(
        role.body[0]["hosts"].as_u64().unwrap_or(9) + role.body[0]["unset"].as_u64().unwrap_or(9),
        0
    );
    Ok(())
}
