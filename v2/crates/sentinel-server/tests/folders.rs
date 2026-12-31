//! HTTP tests for folders, sites and inherited settings (task C1), against
//! a test database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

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
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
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

/// A signed-in client.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
    async fn new(db: &TestDb) -> Result<Self> {
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        );
        let state = AppState {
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
        };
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
        // New accounts are Viewers; these tests change things.
        sqlx::query("UPDATE user_roles SET role_id = 1")
            .execute(state.store.pool())
            .await?;
        let mut client = Self {
            state,
            cookie: String::new(),
        };
        let r = client
            .send(
                "POST",
                "/api/v2/auth/sign-in",
                Some(json!({"username": "noc", "password": PASSWORD})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(client.state.store.pool())
            .await?;
        Ok(client)
    }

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

    async fn create(&mut self, parent: i64, body: Value) -> Result<i64> {
        let mut body = body;
        body["parent_id"] = json!(parent);
        let r = self.send("POST", "/api/v2/folders", Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }

    async fn setting(&mut self, folder: i64, key: &str) -> Result<Value> {
        let r = self
            .send("GET", &format!("/api/v2/folders/{folder}/settings"), None)
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        r.body
            .as_array()
            .and_then(|a| a.iter().find(|s| s["key"] == key).cloned())
            .ok_or_else(|| anyhow!("no {key}"))
    }
}

#[tokio::test]
async fn folders_form_a_tree_with_sites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;

    let anon = Client {
        cookie: String::new(),
        state: c.state.clone(),
    }
    .send("GET", "/api/v2/folders", None)
    .await?;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);

    let hq = c
        .create(
            1,
            json!({
                "name": "HQ",
                "notes": "Main office",
                "site": {
                    "address": "1 Main St, Springfield",
                    "latitude": 29.76,
                    "longitude": -95.37,
                    "networks": ["10.20.0.0/16", "10.21.4.9/24"]
                }
            }),
        )
        .await?;
    let room = c.create(hq, json!({"name": "Server room"})).await?;
    let rack = c.create(room, json!({"name": "Rack A"})).await?;

    let r = c.send("GET", &format!("/api/v2/folders/{rack}"), None).await?;
    assert_eq!(r.body["path"], json!(["HQ", "Server room", "Rack A"]));
    assert_eq!(r.body["site_id"], hq);
    let site = c.send("GET", &format!("/api/v2/folders/{hq}"), None).await?;
    assert_eq!(
        site.body["site"]["networks"],
        json!(["10.20.0.0/16", "10.21.4.0/24"])
    );
    let list = c.send("GET", "/api/v2/folders", None).await?;
    assert_eq!(list.body.as_array().map(Vec::len), Some(4));
    assert_eq!(list.body[0]["name"], "All hosts");

    // Counts include the folders below.
    for (name, folder) in [("core-sw-01", hq), ("ahv-01", rack)] {
        let host = json!({"name": name, "folder_id": folder, "check_mode": "none"});
        let made = c.send("POST", "/api/v2/hosts", Some(host)).await?;
        assert_eq!(made.status, StatusCode::CREATED);
    }
    let list = c.send("GET", "/api/v2/folders", None).await?;
    for (folder, hosts) in [(1, 2), (hq, 2), (room, 1), (rack, 1)] {
        let row = list
            .body
            .as_array()
            .and_then(|l| l.iter().find(|f| f["id"] == folder));
        assert_eq!(row.map(|f| &f["hosts"]), Some(&json!(hosts)), "folder {folder}");
    }
    sqlx::query("DELETE FROM hosts")
        .execute(c.state.store.pool())
        .await?;

    // Names are unique among siblings, in any case.
    let dup = c
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": hq, "name": "server ROOM"})),
        )
        .await?;
    assert_eq!(dup.status, StatusCode::CONFLICT, "{}", dup.body);
    let bad = c
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": hq, "name": "a/b"})),
        )
        .await?;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // No site inside a site, whichever way it would happen.
    let nested = c
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": room, "name": "Closet", "site": {}})),
        )
        .await?;
    assert_eq!(nested.status, StatusCode::CONFLICT, "{}", nested.body);
    let annex = c.create(1, json!({"name": "Annex", "site": {}})).await?;
    let into_site = c
        .send(
            "POST",
            &format!("/api/v2/folders/{annex}/move"),
            Some(json!({"parent_id": room})),
        )
        .await?;
    assert_eq!(into_site.status, StatusCode::CONFLICT);
    let flag_root = c
        .send(
            "PUT",
            "/api/v2/folders/1",
            Some(json!({"name": "All hosts", "site": {}})),
        )
        .await?;
    assert_eq!(flag_root.status, StatusCode::CONFLICT);
    let flag_above = c
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Campus"})),
        )
        .await?;
    let campus = flag_above.body["id"].as_i64().unwrap_or_default();
    let moved = c
        .send(
            "POST",
            &format!("/api/v2/folders/{annex}/move"),
            Some(json!({"parent_id": campus})),
        )
        .await?;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    let campus_site = c
        .send(
            "PUT",
            &format!("/api/v2/folders/{campus}"),
            Some(json!({"name": "Campus", "site": {}})),
        )
        .await?;
    assert_eq!(campus_site.status, StatusCode::CONFLICT, "a site above a site");

    // No folder into itself or below itself; the root stays put.
    for target in [hq, rack] {
        let r = c
            .send(
                "POST",
                &format!("/api/v2/folders/{hq}/move"),
                Some(json!({"parent_id": target})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    }
    let root = c
        .send("POST", "/api/v2/folders/1/move", Some(json!({"parent_id": hq})))
        .await?;
    assert_eq!(root.status, StatusCode::CONFLICT);

    // A move carries everything inside, and leaves the site.
    let moved = c
        .send(
            "POST",
            &format!("/api/v2/folders/{room}/move"),
            Some(json!({"parent_id": campus})),
        )
        .await?;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    let r = c.send("GET", &format!("/api/v2/folders/{rack}"), None).await?;
    assert_eq!(r.body["path"], json!(["Campus", "Server room", "Rack A"]));
    assert!(r.body["site_id"].is_null());

    // Only empty folders are deleted; never the root.
    let full = c.send("DELETE", &format!("/api/v2/folders/{room}"), None).await?;
    assert_eq!(full.status, StatusCode::CONFLICT);
    let root = c.send("DELETE", "/api/v2/folders/1", None).await?;
    assert_eq!(root.status, StatusCode::CONFLICT);
    let gone = c.send("DELETE", &format!("/api/v2/folders/{rack}"), None).await?;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let missing = c.send("GET", &format!("/api/v2/folders/{rack}"), None).await?;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Every change is in the change log.
    let changes: i64 = sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_type = 'folder'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(
        changes, 8,
        "5 creates, 2 moves and 1 delete; refused changes record nothing"
    );
    Ok(())
}

#[tokio::test]
async fn settings_flow_down_and_say_where_they_come_from() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = c.create(1, json!({"name": "HQ", "site": {}})).await?;
    let room = c.create(hq, json!({"name": "Server room"})).await?;

    let interval = c.setting(room, "check.interval_seconds").await?;
    assert_eq!(interval["value"], 60);
    assert_eq!(interval["source"], json!({"kind": "global"}));
    assert_eq!(interval["set_here"], false);

    // Set on the root, then nearer: the nearest wins.
    for (folder, value) in [(1, 120), (hq, 300)] {
        let r = c
            .send(
                "PUT",
                &format!("/api/v2/folders/{folder}/settings/check.interval_seconds"),
                Some(json!({"value": value})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    }
    let interval = c.setting(room, "check.interval_seconds").await?;
    assert_eq!(interval["value"], 300);
    assert_eq!(
        interval["source"],
        json!({"kind": "folder", "folder_id": hq, "folder_name": "HQ"})
    );
    let at_hq = c.setting(hq, "check.interval_seconds").await?;
    assert_eq!(at_hq["set_here"], true);

    let tz = c
        .send(
            "PUT",
            &format!("/api/v2/folders/{hq}/settings/time_zone"),
            Some(json!({"value": "America/Chicago"})),
        )
        .await?;
    assert_eq!(tz.status, StatusCode::NO_CONTENT, "{}", tz.body);
    assert_eq!(c.setting(room, "time_zone").await?["value"], "America/Chicago");

    // Bad values and unknown settings are refused.
    for (key, value, status) in [
        (
            "check.interval_seconds",
            json!(1),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "check.interval_seconds",
            json!("60"),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "time_zone",
            json!("Mars/Olympus_Mons"),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        ("no.such_setting", json!(1), StatusCode::NOT_FOUND),
    ] {
        let r = c
            .send(
                "PUT",
                &format!("/api/v2/folders/{room}/settings/{key}"),
                Some(json!({"value": value})),
            )
            .await?;
        assert_eq!(r.status, status, "{key} = {value}: {}", r.body);
    }

    // Removing it inherits again, from the next folder up.
    let r = c
        .send(
            "DELETE",
            &format!("/api/v2/folders/{hq}/settings/check.interval_seconds"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let interval = c.setting(room, "check.interval_seconds").await?;
    assert_eq!(interval["value"], 120);
    assert_eq!(interval["source"]["folder_name"], "All hosts");

    let changes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_type = 'folder_setting'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(changes, 4);
    Ok(())
}

#[tokio::test]
async fn concurrent_moves_cannot_make_a_cycle() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let a = c.create(1, json!({"name": "A"})).await?;
    let b = c.create(1, json!({"name": "B"})).await?;
    // A under B and B under A at once: one must lose.
    let mut c2 = Client {
        state: c.state.clone(),
        cookie: c.cookie.clone(),
    };
    let (path_a, path_b) = (
        format!("/api/v2/folders/{a}/move"),
        format!("/api/v2/folders/{b}/move"),
    );
    let (x, y) = tokio::join!(
        c.send("POST", &path_a, Some(json!({"parent_id": b}))),
        c2.send("POST", &path_b, Some(json!({"parent_id": a}))),
    );
    let mut statuses = [x?.status, y?.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let roots: i64 = sqlx::query_scalar(
        "WITH RECURSIVE up AS (SELECT id, parent_id FROM folders WHERE id = 1
                               UNION ALL SELECT f.id, f.parent_id FROM folders f JOIN up ON f.parent_id = up.id)
         SELECT count(*) FROM up",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(roots, 3, "every folder is still reachable from the root");
    Ok(())
}

#[tokio::test]
async fn the_position_of_an_address_is_found() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let path = "/api/v2/maps/address-search";
    let ask = |address: &str| Some(json!({ "address": address }));
    let set = |changes: Value| Some(json!({ "changes": changes }));

    // On from the start, with OpenStreetMap.
    let r = c.send("GET", path, None).await?;
    assert_eq!(r.body, json!({"service": "openstreetmap"}));

    // A server of one's own needs a name.
    for bad in [
        json!({"maps.search": "own"}),
        json!({"maps.search": "own", "maps.search_url": "nominatim"}),
    ] {
        let r = c.send("PUT", "/api/v2/settings", set(bad)).await?;
        assert!(
            r.body["error"]["fields"]["maps.search_url"].is_string(),
            "{}",
            r.body
        );
    }

    let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let server = axum::Router::new().route(
        "/search",
        axum::routing::get(
            move |uri: axum::http::Uri, headers: axum::http::HeaderMap| async move {
                let query = uri.query().unwrap_or_default().to_owned();
                let agent = headers[header::USER_AGENT]
                    .to_str()
                    .unwrap_or_default()
                    .to_owned();
                let broken = query.contains("broken");
                seen.lock().expect("lock").push(format!("{agent} {query}"));
                if broken {
                    return "<html>".to_owned();
                }
                json!([{
                    "lat": "29.76", "lon": "-95.36", "display_name": "100, Main Street, Springfield",
                    "address": {"house_number": "100", "road": "Main Street", "city": "Springfield",
                                "ISO3166-2-lvl4": "US-TX", "postcode": "77001", "country_code": "us"},
                }])
                .to_string()
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/search", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, server).await });
    let r = c
        .send(
            "PUT",
            "/api/v2/settings",
            set(json!({"maps.search": "own", "maps.search_url": url})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    assert_eq!(c.send("GET", path, None).await?.body, json!({"service": "own"}));

    let started = std::time::Instant::now();
    let r = c.send("POST", path, ask(" 100 Main St,  Springfield ")).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        r.body,
        json!([{
            "label": "100, Main Street, Springfield",
            "address": "100 Main Street, Springfield, TX 77001",
            "exact": true, "latitude": 29.76, "longitude": -95.36,
        }])
    );
    // The same again is not asked twice; another one waits a second.
    c.send("POST", path, ask("100 Main St, Springfield")).await?;
    let r = c.send("POST", path, ask("broken")).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    let asked = asked.lock().expect("lock").clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].starts_with("Sentinel/"), "{asked:?}");
    assert!(
        asked[0].contains("q=100+Main+St%2C+Springfield&format=jsonv2"),
        "{asked:?}"
    );

    let r = c.send("POST", path, ask("x")).await?;
    assert!(r.body["error"]["fields"]["address"].is_string(), "{}", r.body);

    c.send("PUT", "/api/v2/settings", set(json!({"maps.search": "off"})))
        .await?;
    assert_eq!(c.send("GET", path, None).await?.body, json!({"service": null}));
    let r = c.send("POST", path, ask("100 Main St")).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Only who may change sites can search.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(c.state.store.pool())
        .await?;
    let r = c.send("POST", path, ask("100 Main St")).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn a_site_is_deleted_with_its_folders_unless_something_uses_one() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let site = c.create(1, json!({"name": "Depot", "site": {}})).await?;
    let servers = c.create(site, json!({"name": "Servers"})).await?;
    let backup = c.create(servers, json!({"name": "Backup"})).await?;
    let cameras = c.create(site, json!({"name": "Cameras"})).await?;
    // Its name starts the same, and it is not inside.
    let other = c.create(1, json!({"name": "Depot 2"})).await?;
    let what = format!("/api/v2/folders/{site}/deletion");
    let all = format!("/api/v2/folders/{site}?with={servers},{backup},{cameras}");

    // Everything that uses any of them is said at once, and stops it.
    for sql in [
        format!("INSERT INTO hosts (folder_id, name, check_mode) VALUES ({backup}, 'nas-01', 'none')"),
        format!("INSERT INTO user_scopes (user_id, folder_id) SELECT id, {cameras} FROM users"),
        "INSERT INTO host_groups (name) VALUES ('Cameras')".to_owned(),
        format!(
            "INSERT INTO host_group_conditions (group_id, kind, folder_id) SELECT id, 'folder', {cameras} FROM host_groups WHERE name = 'Cameras'"
        ),
        format!(
            "INSERT INTO redundancy_groups (folder_id, name, all_down) VALUES ({site}, 'Internet', 'high')"
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&pool).await?;
    }
    let plan = sentinel_server::folders::Folders::new(db.store.clone())
        .deletion(&sentinel_server::access::Scope::All, site)
        .await?;
    let found: Vec<_> = plan.in_the_way.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(
        found,
        [
            "1 host is inside. Move or delete it first.",
            "The redundancy group \"Internet\" belongs to Depot.",
            "Someone's access is limited to Depot / Cameras.",
            "The host group \"Cameras\" uses Depot / Cameras.",
        ]
    );
    sqlx::query("DELETE FROM user_scopes").execute(&pool).await?;
    for (sql, text) in [
        ("DELETE FROM hosts", "1 host is inside"),
        ("DELETE FROM redundancy_groups", "redundancy group"),
        ("DELETE FROM host_groups WHERE name = 'Cameras'", "host group"),
    ] {
        let r = c.send("DELETE", &all, None).await?;
        assert_eq!(r.status, StatusCode::CONFLICT);
        assert!(r.body.to_string().contains(text), "{text}: {}", r.body);
        sqlx::query(sql).execute(&pool).await?;
    }

    // What goes along is listed; folders that were not confirmed stay.
    sqlx::query("INSERT INTO circuits (folder_id, name) VALUES ($1, 'Fiber')")
        .bind(site)
        .execute(&pool)
        .await?;
    let r = c.send("GET", &what, None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["in_the_way"], json!([]));
    assert_eq!(r.body["circuits"], json!(["Fiber"]));
    assert_eq!(
        r.body["folders"],
        json!([
            {"id": cameras, "path": ["Cameras"]},
            {"id": servers, "path": ["Servers"]},
            {"id": backup, "path": ["Servers", "Backup"]},
        ])
    );
    for (query, status) in [
        (String::new(), StatusCode::CONFLICT),
        (format!("?with={servers},{cameras}"), StatusCode::CONFLICT),
        ("?with=all".to_owned(), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let r = c
            .send("DELETE", &format!("/api/v2/folders/{site}{query}"), None)
            .await?;
        assert_eq!(r.status, status, "{query}: {}", r.body);
    }

    let r = c.send("DELETE", &all, None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM folders ORDER BY id")
        .fetch_all(&pool)
        .await?;
    assert_eq!(left, [1, other]);
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM config_changes WHERE object_type = 'folder' AND action = 'delete'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(logged, 4, "one entry for each folder");
    Ok(())
}
