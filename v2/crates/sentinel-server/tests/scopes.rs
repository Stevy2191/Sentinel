//! HTTP tests for site scopes and permissions (task B6), against a test
//! database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::links::NewInvite;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::roles;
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

/// Gives a user a role and scope.
async fn grant(state: &AppState, user: i64, role: i64, scope: &[i64]) -> Result<()> {
    let mut conn = state.store.pool().acquire().await?;
    roles::set_user_access(&mut conn, user, &[role], scope).await?;
    Ok(())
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

/// A 404, or a 422 saying a folder field names no folder.
fn not_found_field(r: &Reply) {
    let fields = &r.body["error"]["fields"];
    let named = ["folder_id", "parent_id"]
        .iter()
        .any(|f| fields[f].as_str().is_some_and(|m| m.contains("not found")));
    assert!(
        r.status == StatusCode::NOT_FOUND || (r.status == StatusCode::UNPROCESSABLE_ENTITY && named),
        "{}: {}",
        r.status,
        r.body
    );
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
async fn a_scoped_user_cannot_see_another_site() -> Result<()> {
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
            json!({"parent_id": annex, "name": "Closet"}),
        )
        .await?;

    let editor = {
        let mut conn = state.store.pool().acquire().await?;
        roles::insert(
            &mut conn,
            "Site editor",
            "",
            &[roles::Grant {
                permissions: vec!["inventory.edit".to_owned()],
                everywhere: true,
                host_groups: Vec::new(),
            }],
        )
        .await?
    };
    let tech = account(&state, "annex-tech").await?;
    grant(&state, tech, editor, &[annex]).await?;

    let mut t = sign_in(&state, "annex-tech").await?;
    let me = t.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["roles"][0]["name"], "Site editor");
    assert_eq!(me.body["access"]["permissions"], json!(["inventory.edit"]));

    // Lists hold only the Annex.
    let folders = t.send("GET", "/api/v2/folders", None).await?;
    assert_eq!(folders.status, StatusCode::OK);
    let mut seen = folders.ids();
    seen.sort_unstable();
    assert_eq!(seen, vec![annex, closet]);
    assert_eq!(
        t.send("GET", "/api/v2/hosts", None).await?.ids(),
        vec![annex_host]
    );

    // HQ is "not found", for reads and writes alike.
    for (method, path, body) in [
        ("GET", format!("/api/v2/folders/{hq}"), None),
        ("GET", format!("/api/v2/folders/{hq}/settings"), None),
        ("GET", format!("/api/v2/hosts/{hq_host}"), None),
        ("GET", format!("/api/v2/hosts/{hq_host}/settings"), None),
        (
            "PUT",
            format!("/api/v2/hosts/{hq_host}"),
            Some(json!({"name": "mine", "address": "10.20.0.9"})),
        ),
        ("DELETE", format!("/api/v2/hosts/{hq_host}"), None),
        ("DELETE", format!("/api/v2/folders/{hq}"), None),
        (
            "PUT",
            format!("/api/v2/folders/{hq}"),
            Some(json!({"name": "mine"})),
        ),
    ] {
        let r = t.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}: {}", r.body);
    }
    // Nothing can be put into HQ or moved out of the Annex: the folder is
    // "not found", exactly as if it did not exist.
    let r = t
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": hq, "name": "sneaky", "address": "10.20.0.9"})),
        )
        .await?;
    not_found_field(&r);
    let r = t
        .send(
            "POST",
            &format!("/api/v2/hosts/{annex_host}/move"),
            Some(json!({"folder_id": hq})),
        )
        .await?;
    not_found_field(&r);
    let r = t
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "New site"})),
        )
        .await?;
    not_found_field(&r);

    // Inside the Annex they can work, but not delete or move the Annex
    // itself.
    t.id(
        "POST",
        "/api/v2/hosts",
        json!({"folder_id": closet, "name": "annex-ap-01", "address": "10.20.8.20"}),
    )
    .await?;
    let r = t
        .send("DELETE", &format!("/api/v2/folders/{annex}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = t
        .send(
            "POST",
            &format!("/api/v2/folders/{annex}/move"),
            Some(json!({"parent_id": closet})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // The admin cannot delete a folder someone is limited to.
    let r = noc
        .send("DELETE", &format!("/api/v2/folders/{annex}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    Ok(())
}

#[tokio::test]
async fn viewers_read_and_cannot_change() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (hq, _, hq_host, _) = sites(&mut noc).await?;
    account(&state, "viewer").await?;
    let mut v = sign_in(&state, "viewer").await?;

    let me = v.send("GET", "/api/v2/auth/me", None).await?;
    assert_eq!(me.body["access"]["roles"][0]["name"], "Viewer");
    assert_eq!(me.body["access"]["admin"], false);
    assert_eq!(v.send("GET", "/api/v2/hosts", None).await?.ids().len(), 2);
    assert_eq!(
        v.send("GET", &format!("/api/v2/folders/{hq}"), None)
            .await?
            .status,
        StatusCode::OK
    );
    for (method, path, body) in [
        (
            "POST",
            "/api/v2/folders".to_owned(),
            json!({"parent_id": 1, "name": "X"}),
        ),
        ("PUT", format!("/api/v2/hosts/{hq_host}"), json!({"name": "x"})),
        (
            "POST",
            format!("/api/v2/hosts/{hq_host}/state"),
            json!({"state": "disabled"}),
        ),
    ] {
        let r = v.send(method, &path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    Ok(())
}

#[tokio::test]
async fn invitations_carry_a_role_and_scope() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = state(&db).await?;
    let (noc_id, mut noc) = admin(&state).await?;
    let (_, annex, _, annex_host) = sites(&mut noc).await?;

    state
        .accounts
        .invite(
            &NewInvite {
                username: "jsmith",
                display_name: "J Smith",
                email: "jsmith@example.org",
                role_ids: &[roles::OPERATOR],
                scope_folder_ids: &[annex],
            },
            &Actor::user(noc_id, "noc"),
            &Origin::default(),
        )
        .await?;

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

    Ok(())
}

/// Ports and neighbors as one page of a device shows them (P3-D3, D4).
#[tokio::test]
async fn neighbors_do_not_tell_of_hosts_elsewhere() -> Result<()> {
    use sentinel_store::interfaces::{self, Kind, Place, Seen};
    use sentinel_store::neighbors::{self, Heard};
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, hq_host, annex_host) = sites(&mut noc).await?;
    let mut conn = state.store.pool().acquire().await?;
    let port = |if_index: i64, name: &str, kind: Kind, up: bool| Seen {
        key: name.to_owned(),
        name: name.to_owned(),
        if_index,
        speed_bps: (kind == Kind::Physical).then_some(1_000_000_000),
        admin_status: "up".to_owned(),
        oper_status: if up { "up" } else { "down" }.to_owned(),
        kind,
        ..Seen::default()
    };
    let mut ids = Vec::new();
    for (host, s) in [
        (hq_host, port(1, "Te1/0/3", Kind::Physical, true)),
        (hq_host, port(9, "Po3", Kind::Bundle, true)),
        (annex_host, port(1, "Gi1/0/47", Kind::Physical, true)),
        (annex_host, port(2, "Gi1/0/48", Kind::Physical, false)),
        (annex_host, port(9, "Po1", Kind::Bundle, true)),
    ] {
        ids.push(interfaces::add(&mut conn, host, &s, 1000).await?);
    }
    let member = |id: i64, bundle: i64| Place {
        id,
        bundle_id: Some(bundle),
        role: "uplink",
        reason: "Connected to core-sw-01 (LLDP)".to_owned(),
    };
    interfaces::place(
        &mut conn,
        &[
            member(ids[0], ids[1]),
            member(ids[2], ids[4]),
            member(ids[3], ids[4]),
        ],
    )
    .await?;
    let heard = |protocol: &str, key: &str, name: &str| Heard {
        interface_id: Some(ids[2]),
        protocol: protocol.to_owned(),
        key: key.to_owned(),
        name: name.to_owned(),
        port: "TenGigabitEthernet1/0/3".to_owned(),
        description: format!("told by {protocol}"),
        address: (protocol == "cdp").then(|| "10.20.0.2".to_owned()),
        kind: "switch".to_owned(),
        peer_id: Some(hq_host),
        peer_port_id: Some(ids[0]),
        ..Heard::default()
    };
    let now = [
        heard("lldp", "02:00:00:00:00:01", "core-sw-01.example.org"),
        heard("cdp", "core-sw-01", "core-sw-01"),
    ];
    neighbors::sync(&mut conn, annex_host, &now, true, 1000).await?;
    drop(conn);

    let path = format!("/api/v2/hosts/{annex_host}/neighbors");
    let all = noc.send("GET", &path, None).await?.body;
    assert_eq!(all["neighbors"].as_array().map(Vec::len), Some(1), "{all}");
    let one = &all["neighbors"][0];
    assert_eq!(one["told_by"], json!(["lldp", "cdp"]));
    assert_eq!(one["host"], json!({"id": hq_host, "name": "core-sw-01"}));
    assert_eq!(
        (&one["its_port"], &one["description"], &one["address"]),
        (&json!("Te1/0/3"), &json!("told by cdp"), &json!("10.20.0.2"))
    );
    assert_eq!(
        all["bundles"],
        json!([{
            "port": {"id": ids[4], "name": "Po1"},
            "to": {"id": hq_host, "name": "core-sw-01"},
            "to_name": "core-sw-01.example.org",
            "to_port": "Po3",
            "ports": [
                {"id": ids[2], "name": "Gi1/0/47", "up": true},
                {"id": ids[3], "name": "Gi1/0/48", "up": false},
            ],
            "speed_bps": 1_000_000_000_i64,
            "full_speed_bps": 2_000_000_000_i64,
        }])
    );

    // Someone of the Annex sees what the switch says, and no more.
    let tech = account(&state, "annex-tech").await?;
    grant(&state, tech, 3, &[annex]).await?;
    let mut t = sign_in(&state, "annex-tech").await?;
    let theirs = t.send("GET", &path, None).await?.body;
    let one = &theirs["neighbors"][0];
    assert_eq!((&one["host"], &one["its_port_id"]), (&Value::Null, &Value::Null));
    assert_eq!(one["its_port"], "TenGigabitEthernet1/0/3");
    assert_eq!(theirs["bundles"][0]["to"], Value::Null);
    assert_eq!(theirs["bundles"][0]["to_port"], Value::Null);
    let hq = t
        .send("GET", &format!("/api/v2/hosts/{hq_host}/neighbors"), None)
        .await?;
    assert_eq!(hq.status, StatusCode::NOT_FOUND);

    // A role that a person chose stays.
    let role = format!("/api/v2/hosts/{annex_host}/ports/{}/role", ids[2]);
    let r = noc.send("PUT", &role, Some(json!({"role": "castle"}))).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = noc.send("PUT", &role, Some(json!({"role": "server"}))).await?;
    assert_eq!(
        (&r.body["role"], &r.body["role_set"], &r.body["bundle"]),
        (&json!("server"), &json!(true), &json!(ids[4])),
        "{}",
        r.body
    );
    let mut conn = state.store.pool().acquire().await?;
    interfaces::place(&mut conn, &[member(ids[2], ids[4])]).await?;
    drop(conn);
    let ports = noc
        .send("GET", &format!("/api/v2/hosts/{annex_host}/ports"), None)
        .await?;
    assert_eq!(ports.body[0]["role"], "server");
    let r = noc.send("PUT", &role, Some(json!({"role": null}))).await?;
    assert_eq!(
        (&r.body["role"], &r.body["role_set"]),
        (&json!("access"), &json!(false))
    );
    let elsewhere = format!("/api/v2/hosts/{hq_host}/ports/{}/role", ids[2]);
    let r = noc
        .send("PUT", &elsewhere, Some(json!({"role": "server"})))
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "the port of another host");
    Ok(db.drop_db().await?)
}

/// What a device offers, and what people decide about it (P3-C3).
#[tokio::test]
async fn offers_are_decided_where_people_may_change_things() -> Result<()> {
    use sentinel_store::device_offers::{self, Offered};
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let (_, annex, hq_host, annex_host) = sites(&mut noc).await?;
    let mut conn = state.store.pool().acquire().await?;
    let offered = |name: &str, recommend: &'static str| Offered {
        metric: "part_state".to_owned(),
        instance: name.to_owned(),
        name: name.to_owned(),
        recommend,
    };
    let first = [offered("Fan 1", "watch"), offered("Fan 2", "offer")];
    let mut later = first.to_vec();
    later.extend([offered("Supply 1", "watch"), offered("Supply 2", "watch")]);
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    for host in [annex_host, hq_host] {
        device_offers::sync(&mut conn, host, device_offers::SNMP, &first, now).await?;
        device_offers::sync(&mut conn, host, device_offers::SNMP, &later, now + 60).await?;
    }
    let part = sentinel_store::host_inventory::Facts::from([
        ("kind".to_owned(), "power_supply".to_owned()),
        ("serial".to_owned(), "SIMPSU1".to_owned()),
    ]);
    let parts = std::collections::BTreeMap::from([("PSU 1".to_owned(), part)]);
    sentinel_store::host_inventory::sync(&mut conn, annex_host, &parts, true, now).await?;
    drop(conn);
    let path = format!("/api/v2/hosts/{annex_host}/offers");
    let status = |body: &Value| -> Vec<String> {
        let all = body["offers"].as_array().cloned().unwrap_or_default();
        all.iter()
            .map(|o| o["status"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let r = noc.send("GET", &path, None).await?;
    assert_eq!(
        status(&r.body),
        ["available", "available", "new", "new"],
        "what was there at first is not new: {}",
        r.body
    );

    // Someone who only looks sees their own sites, and decides nothing.
    let viewer = account(&state, "annex-viewer").await?;
    grant(&state, viewer, 3, &[annex]).await?;
    let mut v = sign_in(&state, "annex-viewer").await?;
    assert_eq!(v.send("GET", &path, None).await?.status, StatusCode::OK);
    let inventory = |host: i64| format!("/api/v2/hosts/{host}/inventory");
    let r = v.send("GET", &inventory(annex_host), None).await?;
    assert_eq!(
        (&r.body["parts"][0]["kind"], &r.body["parts"][0]["serial"]),
        (&json!("power_supply"), &json!("SIMPSU1")),
        "{}",
        r.body
    );
    let r = v.send("GET", &inventory(hq_host), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let hq = format!("/api/v2/hosts/{hq_host}/offers");
    assert_eq!(v.send("GET", &hq, None).await?.status, StatusCode::NOT_FOUND);
    let changes = v.send("GET", "/api/v2/devices/changes", None).await?.body;
    assert_eq!(changes.as_array().map(Vec::len), Some(1), "{changes}");
    assert_eq!(
        (&changes[0]["host_id"], &changes[0]["new"], &changes[0]["gone"]),
        (&json!(annex_host), &json!(2), &json!(0))
    );
    let key = |name: &str| json!({"metric": "part_state", "instance": name});
    let choice = json!({"watch": [key("Supply 1")], "ignore": [key("Supply 2")], "reason": "A spare"});
    let r = v.send("POST", &path, Some(choice.clone())).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = noc.send("POST", &path, Some(choice)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        status(&r.body),
        ["available", "available", "watched", "ignored"],
        "{}",
        r.body
    );
    assert_eq!(r.body["offers"][3]["ignored"]["reason"], "A spare");
    let services = noc
        .send("GET", &format!("/api/v2/hosts/{annex_host}/services"), None)
        .await?;
    let names: Vec<&str> = services
        .body
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert!(
        names.contains(&"Supply 1") && names.contains(&"SNMP answers"),
        "{names:?}"
    );
    let r = noc
        .send("POST", &path, Some(json!({"restore": [key("Supply 2")]})))
        .await?;
    assert_eq!(status(&r.body)[3], "available");
    // All or nothing.
    let wrong = json!({"ignore": [key("Fan 1")], "watch": [key("Fan 9")]});
    let r = noc.send("POST", &path, Some(wrong)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = noc.send("GET", &path, None).await?;
    assert_eq!(status(&r.body)[0], "available");

    // The same on other hosts, but only on those that a person may change.
    let elsewhere = |host: i64, name: &str| {
        let name = name.replace(' ', "%20");
        format!("/api/v2/hosts/{host}/offers/elsewhere?metric=part_state&instance={name}")
    };
    let r = noc.send("GET", &elsewhere(annex_host, "Fan 1"), None).await?;
    assert_eq!(r.body["hosts"], json!([hq_host]));
    // It has a check of its own in Annex.
    let r = noc.send("GET", &elsewhere(hq_host, "Supply 1"), None).await?;
    assert_eq!(r.body["hosts"], json!([]));
    let both =
        |ignore: bool| json!({"hosts": [hq_host, annex_host], "offer": key("Fan 1"), "ignore": ignore});
    let several = "/api/v2/devices/offers";
    let r = v.send("POST", several, Some(both(true))).await?;
    assert!(
        [StatusCode::FORBIDDEN, StatusCode::NOT_FOUND].contains(&r.status),
        "{}",
        r.body
    );
    let r = v.send("GET", &elsewhere(annex_host, "Fan 1"), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let first = async |noc: &mut Client, path: &str| -> Result<String> {
        Ok(status(&noc.send("GET", path, None).await?.body).swap_remove(0))
    };
    for (ignore, then) in [(true, "ignored"), (false, "available")] {
        let r = noc.send("POST", several, Some(both(ignore))).await?;
        assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
        assert_eq!(first(&mut noc, &path).await?, then);
        assert_eq!(first(&mut noc, &hq).await?, then);
        let r = noc.send("GET", &elsewhere(annex_host, "Fan 1"), None).await?;
        let left = if ignore { json!([]) } else { json!([hq_host]) };
        assert_eq!(r.body["hosts"], left);
    }
    // Someone who may change only the hosts of one site.
    let editor = account(&state, "annex-editor").await?;
    let role = json!({"name": "Annex editor", "permissions": ["inventory.edit"]});
    let role = noc.id("POST", "/api/v2/roles", role).await?;
    grant(&state, editor, role, &[annex]).await?;
    let mut e = sign_in(&state, "annex-editor").await?;
    let r = e.send("GET", &elsewhere(annex_host, "Fan 1"), None).await?;
    assert_eq!(r.body["hosts"], json!([]), "{}", r.body);
    let r = e.send("POST", several, Some(both(true))).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    assert_eq!(first(&mut noc, &path).await?, "available");
    let r = noc
        .send(
            "POST",
            several,
            Some(json!({"hosts": [], "offer": key("Fan 1"), "ignore": true})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(db.drop_db().await?)
}
