//! HTTP tests for the list pages' data: status, live changes and saved
//! views (task E2), against a test database (they skip without one; see
//! `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::live::Change;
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

    async fn ok(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.send(method, path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        Ok(r.body)
    }
}

/// What the state engine would have stored.
async fn set_state(c: &Client, host: i64, service: &str, state: &str, ago: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         VALUES ($1, $2, $3, 'hard', $3 || ' output', now(),
                 jsonb_build_object('last_change', extract(epoch FROM now())::bigint - $4))
         ON CONFLICT (host_id, service) DO UPDATE SET state = $3, output = $3 || ' output', last_check = now()",
    )
    .bind(host)
    .bind(service)
    .bind(state)
    .bind(ago)
    .execute(c.state.store.pool())
    .await?;
    Ok(())
}

fn names(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .map(|a| a.iter().filter_map(|i| i["name"].as_str()).collect())
        .unwrap_or_default()
}

/// Two sites; core-sw-01 is up with a critical service, annex-01 is down.
async fn inventory(c: &mut Client) -> Result<(i64, i64, i64)> {
    let id = |v: Value| v["id"].as_i64().context("no id");
    let hq = id(c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "HQ", "site": {}})),
        )
        .await?)?;
    let floor = id(c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": hq, "name": "Floor 2"})),
        )
        .await?)?;
    let annex = id(c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Annex", "site": {}})),
        )
        .await?)?;
    let mut ids = Vec::new();
    for (folder, name, address) in [
        (floor, "core-sw-01", "10.20.0.2"),
        (hq, "core-sw-02", "10.20.0.10"),
        (annex, "annex_01", "10.20.40.2"),
    ] {
        let host = id(c
            .ok(
                "POST",
                "/api/v2/hosts",
                Some(json!({"folder_id": folder, "name": name, "address": address})),
            )
            .await?)?;
        for (service, kind, params) in [("Ping", "icmp", json!({})), ("SSH", "tcp", json!({"port": 22}))] {
            c.ok(
                "POST",
                &format!("/api/v2/hosts/{host}/services"),
                Some(json!({"name": service, "kind": kind, "params": params})),
            )
            .await?;
        }
        ids.push(host);
    }
    set_state(c, ids[0], "", "UP", 600).await?;
    set_state(c, ids[0], "SSH", "CRITICAL", 300).await?;
    set_state(c, ids[0], "Ping", "OK", 600).await?;
    set_state(c, ids[1], "", "UP", 600).await?;
    set_state(c, ids[2], "", "DOWN", 60).await?;
    set_state(c, ids[2], "Ping", "CRITICAL", 60).await?;
    Ok((ids[0], ids[1], annex))
}

#[tokio::test]
async fn hosts_come_worst_first_one_page_at_a_time() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, _, annex) = inventory(&mut c).await?;

    let all = c.ok("GET", "/api/v2/status/hosts", None).await?;
    assert_eq!(names(&all), ["annex_01", "core-sw-01", "core-sw-02"]);
    let first = &all["items"][1];
    assert_eq!(first["state"], "up");
    assert_eq!(first["output"], "UP output");
    // The nearest site above its folder.
    assert_eq!(first["site"]["name"], "HQ");
    assert_eq!(
        first["services"],
        json!({"total": 2, "critical": 1, "warning": 0, "unknown": 0, "pending": 0})
    );
    assert!(first["since"].as_str().is_some_and(|s| s.ends_with('Z')));
    assert_eq!(all["items"][2]["services"]["pending"], 2);

    // A page says how many there are in all (#51).
    let page = c
        .ok("GET", "/api/v2/status/hosts?limit=1&offset=1&sort=address", None)
        .await?;
    assert_eq!((names(&page), &page["total"]), (vec!["core-sw-02"], &json!(3)));
    let past = c.ok("GET", "/api/v2/status/hosts?offset=100", None).await?;
    assert_eq!((names(&past), &past["total"]), (vec![], &json!(3)));
    for (query, want) in [
        ("sort=name&dir=desc", vec!["core-sw-02", "core-sw-01", "annex_01"]),
        ("state=down", vec!["annex_01"]),
        ("state=down,up&q=CORE&sort=name", vec!["core-sw-01", "core-sw-02"]),
        ("q=10.20.40", vec!["annex_01"]),
        // Typed wildcards mean themselves.
        ("q=_01", vec!["annex_01"]),
        ("q=%25", vec![]),
    ] {
        let r = c
            .ok("GET", &format!("/api/v2/status/hosts?{query}"), None)
            .await?;
        assert_eq!(names(&r), want, "{query}");
    }
    let r = c
        .ok("GET", &format!("/api/v2/status/hosts?folder_id={annex}"), None)
        .await?;
    assert_eq!(names(&r), ["annex_01"]);

    c.ok(
        "POST",
        &format!("/api/v2/hosts/{core}/state"),
        Some(json!({"state": "paused", "note": "Moving racks"})),
    )
    .await?;
    let r = c.ok("GET", "/api/v2/status/hosts?state=paused", None).await?;
    assert_eq!(names(&r), ["core-sw-01"]);
    assert_eq!(r["items"][0]["output"], "Moving racks");
    let r = c
        .ok("GET", &format!("/api/v2/status/services?host_id={core}"), None)
        .await?;
    assert_eq!(r["items"][0]["state"], "paused");

    for bad in [
        "state=broken",
        "sort=password",
        "limit=0",
        "limit=501",
        "offset=-1",
        "dir=up",
    ] {
        let r = c
            .send("GET", &format!("/api/v2/status/hosts?{bad}"), None)
            .await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    Ok(())
}

#[tokio::test]
async fn hosts_carry_their_tags() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, _, annex) = inventory(&mut c).await?;
    let groups = c.ok("GET", "/api/v2/tags/groups", None).await?;
    let pick = |group: &str, choice: &str| {
        let g = groups.as_array()?.iter().find(|g| g["built_in"] == group)?;
        let ch = g["choices"]
            .as_array()?
            .iter()
            .find(|x| x["built_in"] == choice)?;
        Some((g["id"].as_i64()?, ch["id"].as_i64()?))
    };
    // Role fills in Category and Criticality; those are not people's.
    let (role, core_role) = pick("role", "core").context("no core role")?;
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{core}/tags/{role}"),
        Some(json!({"choice_id": core_role})),
    )
    .await?;
    let (env, test) = pick("environment", "test").context("no test environment")?;
    c.ok(
        "PUT",
        &format!("/api/v2/folders/{annex}/tags/{env}"),
        Some(json!({"choice_id": test})),
    )
    .await?;
    let tags = |page: &Value| -> Vec<Vec<(Value, Value)>> {
        page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| {
                h["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| (t["group"].clone(), t["source"]["kind"].clone()))
                    .collect()
            })
            .collect()
    };
    let r = c.ok("GET", "/api/v2/status/hosts?sort=name", None).await?;
    assert_eq!(names(&r), ["annex_01", "core-sw-01", "core-sw-02"]);
    assert_eq!(
        tags(&r),
        [
            // Those of people first, then what Sentinel filled in.
            vec![
                (json!("Environment"), json!("folder")),
                (json!("Criticality"), json!("default"))
            ],
            vec![
                (json!("Role"), json!("host")),
                (json!("Criticality"), json!("automatic")),
                (json!("Category"), json!("automatic")),
                (json!("Environment"), json!("default")),
            ],
            vec![
                (json!("Criticality"), json!("default")),
                (json!("Environment"), json!("default")),
            ],
        ]
    );
    // A hidden group's tags stay out of the list.
    let group = groups
        .as_array()
        .and_then(|a| a.iter().find(|g| g["id"] == role))
        .context("no role group")?;
    c.ok(
        "PUT",
        &format!("/api/v2/tags/groups/{role}"),
        Some(json!({"name": "Role", "description": "", "hidden": true, "choices": group["choices"]})),
    )
    .await?;
    let r = c.ok("GET", "/api/v2/status/hosts?q=core-sw-01", None).await?;
    let left = tags(&r);
    assert!(
        !left[0].is_empty() && left[0].iter().all(|t| t.0 != "Role"),
        "{left:?}"
    );
    Ok(())
}

#[tokio::test]
async fn services_come_worst_and_newest_first() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, _, _) = inventory(&mut c).await?;
    let all = c.ok("GET", "/api/v2/status/services", None).await?;
    assert_eq!(all["total"], 6);
    let first: Vec<_> = all["items"]
        .as_array()
        .context("no items")?
        .iter()
        .take(2)
        .map(|s| (s["host"]["name"].as_str(), s["state"].as_str()))
        .collect();
    assert_eq!(
        first,
        [
            (Some("annex_01"), Some("critical")),
            (Some("core-sw-01"), Some("critical"))
        ]
    );
    let r = c
        .ok("GET", "/api/v2/status/services?state=critical&kind=tcp", None)
        .await?;
    assert_eq!((names(&r), &r["total"]), (vec!["SSH"], &json!(1)));
    for sort in ["host", "name", "kind", "since", "last_check"] {
        for dir in ["asc", "desc"] {
            let r = c
                .ok(
                    "GET",
                    &format!("/api/v2/status/services?sort={sort}&dir={dir}"),
                    None,
                )
                .await?;
            assert_eq!(r["total"], 6);
        }
    }

    // The small graph has the check's gauges.
    let id = r["items"][0]["id"].as_i64().context("no id")?;
    let mut conn = db.store.pool().acquire().await?;
    let series = sqlx::query_scalar::<_, i64>(
        "INSERT INTO series (host_id, service, metric, kind, unit) VALUES ($1, 'SSH', 'tcp.connect_ms', 'gauge', 'ms')
         RETURNING id",
    )
    .bind(core)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO metrics (series_id, at, value) SELECT $1, now() - n * interval '1 minute', n
         FROM generate_series(1, 30) n",
    )
    .bind(series)
    .execute(&mut *conn)
    .await?;
    drop(conn);
    let g = c
        .ok(
            "GET",
            &format!("/api/v2/status/services/{id}/graph?hours=1"),
            None,
        )
        .await?;
    assert_eq!(g["series"][0]["unit"], "ms");
    assert_eq!(g["series"][0]["points"].as_array().map(Vec::len), Some(30));
    let g = c
        .ok("GET", &format!("/api/v2/status/hosts/{core}/graph"), None)
        .await?;
    assert_eq!(g["series"], json!([]));
    let r = c.send("GET", "/api/v2/status/services/999/graph", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn people_limited_to_a_site_see_only_its_hosts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, _, annex) = inventory(&mut c).await?;
    limit_to(&c, annex).await?;
    let r = c.ok("GET", "/api/v2/status/hosts", None).await?;
    assert_eq!((names(&r), &r["total"]), (vec!["annex_01"], &json!(1)));
    let r = c.ok("GET", "/api/v2/status/services", None).await?;
    assert_eq!(r["total"], 2);
    let r = c
        .send("GET", &format!("/api/v2/status/hosts/{core}/graph"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn lists_are_grouped_and_filtered_by_tag() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, core2, _) = inventory(&mut c).await?;

    // Annex first: it has the worst host. Its one host, then HQ's two.
    let r = c.ok("GET", "/api/v2/status/hosts?group=site", None).await?;
    assert_eq!(names(&r), ["annex_01", "core-sw-01", "core-sw-02"]);
    assert_eq!(r["items"][0]["group_total"], 1);
    assert_eq!(r["items"][1]["group_total"], 2);
    // By name, groups are in the order of their names.
    let r = c
        .ok(
            "GET",
            "/api/v2/status/hosts?group=site&sort=name&dir=desc&limit=2",
            None,
        )
        .await?;
    assert_eq!(names(&r), ["annex_01", "core-sw-02"]);
    assert_eq!(r["items"][1]["group_total"], 2);
    let r = c.ok("GET", "/api/v2/status/services?group=host", None).await?;
    let hosts: Vec<_> = r["items"]
        .as_array()
        .context("no items")?
        .iter()
        .filter_map(|s| s["host"]["name"].as_str())
        .collect();
    assert_eq!(hosts[..2], ["annex_01", "annex_01"]);
    assert_eq!(r["items"][0]["group_total"], 2);
    assert!(r["items"][0].get("web_link").is_none());

    let groups = c.ok("GET", "/api/v2/tags/groups", None).await?;
    let choice = |group: &str, n: usize| {
        let g = groups.as_array()?.iter().find(|g| g["built_in"] == group)?;
        Some((g["id"].as_i64()?, g["choices"][n]["id"].as_i64()?))
    };
    let (role, first) = choice("role", 0).context("no role")?;
    let (_, second) = choice("role", 1).context("no role")?;
    let (critical, high) = choice("criticality", 0).context("no criticality")?;
    for (host, group, choice) in [(core, role, first), (core2, role, second), (core, critical, high)] {
        c.ok(
            "PUT",
            &format!("/api/v2/hosts/{host}/tags/{group}"),
            Some(json!({"choice_id": choice})),
        )
        .await?;
    }
    for (tag, want) in [
        (format!("{first}"), vec!["core-sw-01"]),
        (format!("{first},{second}"), vec!["core-sw-01", "core-sw-02"]),
        (format!("{second},{high}"), vec![]),
        ("999999".to_owned(), vec![]),
    ] {
        let r = c
            .ok("GET", &format!("/api/v2/status/hosts?tag={tag}"), None)
            .await?;
        assert_eq!(names(&r), want, "{tag}");
    }
    let r = c
        .ok("GET", &format!("/api/v2/status/services?tag={first}"), None)
        .await?;
    assert_eq!(r["total"], 2);
    let r = c.send("GET", "/api/v2/status/hosts?tag=core", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let r = c.ok("GET", "/api/v2/status/hosts?q=core-sw-01", None).await?;
    assert_eq!(r["items"][0]["web_link"], "https://10.20.0.2/");
    Ok(())
}

#[tokio::test]
async fn hosts_have_a_kind_to_sort_group_and_filter_by() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, _, annex) = inventory(&mut c).await?;
    let kinds = |r: &Value| -> Vec<(String, String)> {
        r["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| Some((h["name"].as_str()?.to_owned(), h["kind"].as_str()?.to_owned())))
            .collect()
    };
    let pair = |name: &str, kind: &str| (name.to_owned(), kind.to_owned());

    // Without a Role, what it was added as. A Role says more.
    sqlx::query("UPDATE hosts SET kind = 'ups' WHERE name = 'core-sw-02'")
        .execute(c.state.store.pool())
        .await?;
    let groups = c.ok("GET", "/api/v2/tags/groups", None).await?;
    let role = groups
        .as_array()
        .and_then(|g| g.iter().find(|g| g["built_in"] == "role"))
        .context("no role")?;
    let choice = role["choices"]
        .as_array()
        .and_then(|c| c.iter().find(|c| c["built_in"] == "core"))
        .context("no core")?;
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{core}/tags/{}", role["id"]),
        Some(json!({"choice_id": choice["id"]})),
    )
    .await?;
    let r = c.ok("GET", "/api/v2/status/hosts?sort=kind", None).await?;
    assert_eq!(
        kinds(&r),
        [
            pair("core-sw-01", "Core switch"),
            pair("annex_01", "Device"),
            pair("core-sw-02", "UPS"),
        ]
    );
    // Grouped, the kind with the worst host comes first.
    let r = c.ok("GET", "/api/v2/status/hosts?group=kind", None).await?;
    assert_eq!(names(&r), ["annex_01", "core-sw-01", "core-sw-02"]);
    assert_eq!(r["items"][0]["group_total"], 1);
    let r = c
        .ok("GET", "/api/v2/status/hosts?kind=core%20switch", None)
        .await?;
    assert_eq!((names(&r), &r["total"]), (vec!["core-sw-01"], &json!(1)));
    let r = c.ok("GET", "/api/v2/status/hosts?kind=Printer", None).await?;
    assert_eq!(r["total"], 0);

    // A name people gave the Role is shown as they wrote it.
    sqlx::query("UPDATE tag_choices SET name = 'backbone' WHERE built_in = 'core'")
        .execute(c.state.store.pool())
        .await?;
    let r = c.ok("GET", "/api/v2/status/host-kinds", None).await?;
    assert_eq!(
        r,
        json!([{"name": "Backbone", "hosts": 1}, {"name": "Device", "hosts": 1}, {"name": "UPS", "hosts": 1}])
    );
    let r = c
        .ok("GET", "/api/v2/status/host-kinds?outside=true", None)
        .await?;
    assert_eq!(r, json!([]));
    // Only of what they may see.
    limit_to(&c, annex).await?;
    let r = c.ok("GET", "/api/v2/status/host-kinds", None).await?;
    assert_eq!(r, json!([{"name": "Device", "hosts": 1}]));
    Ok(())
}

#[tokio::test]
async fn everything_that_matches_is_downloaded() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (_, _, annex) = inventory(&mut c).await?;
    let text = |c: &Client, path: &'static str| {
        let req = Request::get(path)
            .header(header::HOST, "monitor.example.org")
            .header(header::COOKIE, &c.cookie)
            .body(Body::empty());
        let state = c.state.clone();
        async move {
            let mut req = req?;
            let addr: SocketAddr = "10.20.1.50:40000".parse()?;
            req.extensions_mut().insert(ConnectInfo(addr));
            let res = app(state).oneshot(req).await?;
            anyhow::ensure!(
                res.headers()[header::CONTENT_DISPOSITION] == "attachment; filename=\"services.csv\""
            );
            Ok::<_, anyhow::Error>(String::from_utf8(
                res.into_body().collect().await?.to_bytes().to_vec(),
            )?)
        }
    };
    let csv = text(&c, "/api/v2/status/services.csv?sort=name&limit=1").await?;
    assert_eq!(csv.lines().count(), 7);
    assert!(csv.contains("\r\ncore-sw-01,SSH,critical,tcp,HQ,"), "{csv}");
    limit_to(&c, annex).await?;
    let csv = text(&c, "/api/v2/status/services.csv").await?;
    assert_eq!(csv.lines().count(), 3);
    Ok(())
}

/// Makes the user a Viewer of one folder.
async fn limit_to(c: &Client, folder: i64) -> Result<()> {
    sqlx::query("UPDATE user_roles SET role_id = 3")
        .execute(c.state.store.pool())
        .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users")
        .bind(folder)
        .execute(c.state.store.pool())
        .await?;
    Ok(())
}

/// Reads events from an open stream.
struct Events(Body);

impl Events {
    async fn open(c: &Client) -> Result<(StatusCode, Self)> {
        let mut req = Request::get("/api/v2/live")
            .header(header::HOST, "monitor.example.org")
            .header(header::COOKIE, &c.cookie)
            .body(Body::empty())?;
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(c.state.clone()).oneshot(req).await?;
        Ok((res.status(), Self(res.into_body())))
    }

    /// The next event's text; `None` when the stream ended.
    async fn next(&mut self) -> Result<Option<String>> {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(5), self.0.frame()).await?;
        Ok(match frame {
            Some(f) => f?
                .into_data()
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned()),
            None => None,
        })
    }
}

#[tokio::test]
async fn open_tabs_hear_which_hosts_changed() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, core2, annex) = inventory(&mut c).await?;
    let mut all = c.state.live.subscribe(0).context("no stream")?;
    c.state.live.listen(&db.store);
    // Listening has started once this arrives.
    assert_eq!(all.changes.recv().await?, Change::All);

    let (status, mut events) = Events::open(&c).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events.next().await?.as_deref(),
        Some("event: ready\ndata: {}\n\n")
    );

    // The same state again is no news; a new one is, once per host.
    set_state(&c, core2, "", "UP", 0).await?;
    set_state(&c, core, "SSH", "OK", 0).await?;
    set_state(&c, core, "Ping", "WARNING", 0).await?;
    let e = events.next().await?.unwrap_or_default();
    assert_eq!(
        e,
        format!("event: change\ndata: {{\"hosts\":[{core}],\"all\":false}}\n\n")
    );
    c.ok("DELETE", &format!("/api/v2/hosts/{core2}"), None).await?;
    let e = events.next().await?.unwrap_or_default();
    assert!(e.contains(&format!("[{core2}]")), "{e}");

    // Someone limited to a site hears only about its hosts.
    limit_to(&c, annex).await?;
    let (_, mut theirs) = Events::open(&c).await?;
    theirs.next().await?;
    set_state(&c, core, "SSH", "CRITICAL", 0).await?;
    events.next().await?;
    c.state.live.send(Change::All);
    let e = theirs.next().await?.unwrap_or_default();
    assert!(e.contains("\"all\":true"), "{e}");

    c.state.live.send(Change::Closing);
    while events.next().await?.is_some() {}
    assert_eq!(theirs.next().await?, None);
    let mut stranger = c;
    stranger.cookie.clear();
    assert_eq!(Events::open(&stranger).await?.0, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn views_are_saved_per_person_and_page() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let save = |name: &str, query: &str| json!({"page": "services", "name": name, "query": query});
    c.ok(
        "PUT",
        "/api/v2/views",
        Some(save(" All critical ", "state=critical")),
    )
    .await?;
    let v = c
        .ok(
            "PUT",
            "/api/v2/views",
            Some(save("all CRITICAL", "state=critical&sort=since")),
        )
        .await?;
    let r = c.ok("GET", "/api/v2/views?page=services", None).await?;
    assert_eq!(
        r,
        json!([{"id": v["id"], "name": "all CRITICAL", "query": "state=critical&sort=since"}])
    );
    assert_eq!(c.ok("GET", "/api/v2/views?page=hosts", None).await?, json!([]));

    let r = c.send("PUT", "/api/v2/views", Some(save("  ", ""))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        c.send("GET", "/api/v2/views?page=secrets", None).await?.status,
        StatusCode::BAD_REQUEST
    );
    for i in 1..50 {
        c.ok("PUT", "/api/v2/views", Some(save(&format!("View {i}"), "")))
            .await?;
    }
    let r = c.send("PUT", "/api/v2/views", Some(save("One more", ""))).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // Replacing one still works when full.
    c.ok("PUT", "/api/v2/views", Some(save("View 1", "q=x"))).await?;

    let path = format!("/api/v2/views/{}", v["id"]);
    assert_eq!(
        c.send("DELETE", &path, None).await?.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(c.send("DELETE", &path, None).await?.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn a_hosts_history_shows_states_problems_and_changes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (core, annex, _) = inventory(&mut c).await?;
    sqlx::query("DELETE FROM check_status")
        .execute(c.state.store.pool())
        .await?;
    sqlx::query("DELETE FROM state_changes")
        .execute(c.state.store.pool())
        .await?;
    for (state, ago) in [("OK", 60), ("OK", 40), ("CRITICAL", 20), ("OK", 0)] {
        set_state(&c, core, "SSH", state, ago).await?;
    }
    set_state(&c, core, "", "UP", 60).await?;
    set_state(&c, annex, "", "DOWN", 60).await?;

    // One host's row, for its page.
    let one = c
        .ok("GET", &format!("/api/v2/status/hosts?host_id={core}"), None)
        .await?;
    assert_eq!(names(&one), ["core-sw-01"]);

    let path = format!("/api/v2/hosts/{core}/history");
    let all = c.ok("GET", &path, None).await?;
    assert_eq!(all["total"], 4);
    let all = &all["items"];
    let seen: Vec<(&str, Option<&str>, &str)> = all
        .as_array()
        .context("list")?
        .iter()
        .map(|r| {
            (
                r["service"].as_str().unwrap_or_default(),
                r["old_state"].as_str(),
                r["state"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    // The second OK changed nothing.
    assert_eq!(
        seen,
        [
            ("", None, "UP"),
            ("SSH", Some("CRITICAL"), "OK"),
            ("SSH", Some("OK"), "CRITICAL"),
            ("SSH", None, "OK"),
        ]
    );
    let host_check = c.ok("GET", &format!("{path}?service_id=0"), None).await?;
    assert_eq!(host_check["total"], 1);
    assert_eq!(host_check["items"].as_array().map(Vec::len), Some(1));
    let ssh = all[1]["service_id"].as_i64().context("id")?;
    let page = c
        .ok("GET", &format!("{path}?service_id={ssh}&limit=1&offset=1"), None)
        .await?;
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"][0]["state"], "CRITICAL");
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));
    // Past the end there are no rows, but still the total.
    let page = c.ok("GET", &format!("{path}?offset=50"), None).await?;
    assert_eq!(page, json!({"items": [], "total": 4}));
    // Another host's service is not found here.
    let r = c
        .send(
            "GET",
            &format!("/api/v2/hosts/{annex}/history?service_id={ssh}"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A renamed service keeps its history; a removed one takes it along.
    let service = c.ok("GET", &format!("/api/v2/services/{ssh}"), None).await?;
    c.ok(
        "PUT",
        &format!("/api/v2/services/{ssh}"),
        Some(json!({"name": "Secure shell", "kind": "tcp", "params": service["params"]})),
    )
    .await?;
    let r = c.ok("GET", &format!("{path}?service_id={ssh}"), None).await?;
    assert_eq!(r["items"].as_array().map(Vec::len), Some(3));

    for (closed, output) in [(true, "old"), (false, "open"), (true, "newer")] {
        sqlx::query(
            "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at)
             VALUES ($1, 'Secure shell', 'high', $2, clock_timestamp(), clock_timestamp(),
                     CASE WHEN $3 THEN clock_timestamp() END)",
        )
        .bind(core)
        .bind(output)
        .bind(closed)
        .execute(c.state.store.pool())
        .await?;
    }
    let r = c
        .ok("GET", &format!("/api/v2/hosts/{core}/problems"), None)
        .await?;
    assert_eq!(r["total"], 3);
    let r = &r["items"];
    let outputs: Vec<&str> = r
        .as_array()
        .context("list")?
        .iter()
        .filter_map(|p| p["output"].as_str())
        .collect();
    assert_eq!(outputs, ["open", "newer", "old"]);
    assert_eq!(r[0]["service_id"], ssh);
    assert_eq!(r[0]["closed_at"], Value::Null);
    let page = c
        .ok(
            "GET",
            &format!("/api/v2/hosts/{core}/problems?limit=1&offset=2"),
            None,
        )
        .await?;
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"][0]["output"], "old");

    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{core}/settings/check.interval_seconds"),
        Some(json!({"value": 120})),
    )
    .await?;
    let r = c
        .ok("GET", &format!("/api/v2/hosts/{core}/changes"), None)
        .await?;
    assert_eq!(r["total"], 5);
    let r = &r["items"];
    let what: Vec<String> = r
        .as_array()
        .context("list")?
        .iter()
        .map(|p| format!("{} {} {}", p["action"], p["object_type"], p["name"]).replace('"', ""))
        .collect();
    assert_eq!(
        what,
        [
            "create host_setting check.interval_seconds",
            "update service Secure shell",
            "create service SSH",
            "create service Ping",
            "create host core-sw-01",
        ]
    );
    assert_eq!(r[1]["diff"][0]["before"], "SSH");
    assert_eq!(r[0]["actor"], "noc");
    let page = c
        .ok(
            "GET",
            &format!("/api/v2/hosts/{core}/changes?limit=2&offset=4"),
            None,
        )
        .await?;
    assert_eq!(page["total"], 5);
    assert_eq!(page["items"][0]["name"], "core-sw-01");
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));

    // The names a trigger can use.
    sqlx::query(
        "INSERT INTO series (host_id, service, metric, kind, unit) VALUES ($1, '', 'rtt_avg', 'gauge', 'ms')",
    )
    .bind(core)
    .execute(c.state.store.pool())
    .await?;
    let r = c
        .ok("GET", &format!("/api/v2/hosts/{core}/metrics"), None)
        .await?;
    assert!(
        r.as_array()
            .context("list")?
            .contains(&json!({"service": "", "metric": "rtt_avg", "instance": "", "unit": "ms"})),
        "{r}"
    );

    // Old rows go after a year.
    sqlx::query("UPDATE state_changes SET at = now() - interval '366 days' WHERE state = 'UP'")
        .execute(c.state.store.pool())
        .await?;
    sentinel_server::retention::apply(&c.state.store, &c.state.settings).await?;
    let r = c.ok("GET", &format!("{path}?service_id=0"), None).await?;
    assert_eq!(r, json!({"items": [], "total": 0}));
    c.ok("DELETE", &format!("/api/v2/services/{ssh}"), None).await?;
    assert_eq!(c.ok("GET", &path, None).await?, json!({"items": [], "total": 0}));

    // Viewers see what happened, not who changed what.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(c.state.store.pool())
        .await?;
    c.ok("GET", &path, None).await?;
    for (method, path) in [
        ("GET", format!("/api/v2/hosts/{core}/changes")),
        ("POST", format!("/api/v2/hosts/{core}/tools/ping")),
        ("POST", format!("/api/v2/hosts/{core}/tools/traceroute")),
    ] {
        let r = c.send(method, &path, None).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn tools_reach_only_the_stored_address_and_are_audited() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let me = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "monitor", "address": "127.0.0.1"})),
        )
        .await?;
    let r = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{}/tools/traceroute", me["id"]),
            None,
        )
        .await?;
    assert_eq!(r["reached"], true, "{r}");
    assert_eq!(r["hops"][0]["address"], "127.0.0.1");
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'tools.traceroute' AND target_type = 'host'",
    )
    .fetch_one(c.state.store.pool())
    .await?;
    assert_eq!(audited, 1);

    let bare = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "no-address", "check_mode": "none"})),
        )
        .await?;
    let r = c
        .send("POST", &format!("/api/v2/hosts/{}/tools/ping", bare["id"]), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    Ok(())
}
