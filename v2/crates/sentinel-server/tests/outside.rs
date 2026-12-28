//! Outside services (phase 4, F9), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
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
    async fn new(db: &TestDb, name: &str, role: i32) -> Result<Self> {
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        );
        let push = sentinel_server::push::PushIntake::default();
        let state = AppState {
            store,
            settings,
            accounts,
            web_dir: None,
            trusted_proxies: default_trusted_proxies().into(),
            checks: None,
            push,
            live: sentinel_server::live::Live::default(),
            snmp: sentinel_snmp::Snmp::default(),
            tools: sentinel_server::tools::Tools::default(),
        };
        let pw = SecretString::from(PASSWORD);
        state
            .accounts
            .create_local(
                &NewAccount {
                    username: name,
                    display_name: "",
                    email: None,
                    password: &pw,
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        sqlx::query(
            "UPDATE user_roles SET role_id = $2 WHERE user_id = (SELECT id FROM users WHERE username = $1)",
        )
        .bind(name)
        .bind(role)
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
                Some(json!({"username": name, "password": PASSWORD})),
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

/// A web server with these pages.
async fn vendor(pages: &'static [(&'static str, &'static str)]) -> Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let mut router = axum::Router::new();
    for (path, body) in pages {
        router = router.route(path, axum::routing::get(move || async move { *body }));
    }
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(base)
}

const SUMMARY: &str = r#"{"status": {"indicator": "minor", "description": "Minor Service Outage"},
    "components": [{"id": "1", "name": "Meetings", "status": "partial_outage"}, {"id": "2", "name": "Chat", "status": "operational"}],
    "incidents": [{"name": "Some people cannot join", "status": "investigating"}]}"#;

/// Writes down what a check said, as the checks themselves do.
async fn says(c: &Client, host: i64, service: &str, state: &str, output: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         VALUES ($1, $2, $3, 'hard', $4, now(), jsonb_build_object('last_change', 1798200000))
         ON CONFLICT (host_id, service) DO UPDATE SET state = EXCLUDED.state, output = EXCLUDED.output",
    )
    .bind(host)
    .bind(service)
    .bind(state)
    .bind(output)
    .execute(c.state.store.pool())
    .await?;
    sqlx::query(
        "UPDATE state_changes SET at = now() - INTERVAL '1 hour' WHERE at > now() - INTERVAL '30 minutes'",
    )
    .execute(c.state.store.pool())
    .await?;
    Ok(())
}

async fn add(c: &mut Client, name: &str, body: Value) -> Result<i64> {
    let mut body = body;
    body["name"] = json!(name);
    body["folder_id"] = json!(1);
    let made = c.ok("POST", "/api/v2/outside", Some(body)).await?;
    Ok(made["id"].as_i64().unwrap_or_default())
}

#[tokio::test]
async fn finds_the_feed_of_a_status_page() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let base = vendor(&[("/", "<html>All fine</html>"), ("/api/v2/summary.json", SUMMARY)]).await?;
    let found = c
        .ok("POST", "/api/v2/outside/look", Some(json!({ "link": base })))
        .await?;
    assert_eq!(
        found,
        json!({
            "url": format!("{base}/api/v2/summary.json"),
            "state": "WARNING",
            "says": "They report: Meetings partial outage. Some people cannot join.",
            "parts": [
                {"name": "Meetings", "state": "WARNING", "product": false, "edition": null},
                {"name": "Chat", "state": "OK", "product": false, "edition": null}
            ],
            "regions": [],
        })
    );

    // One that names its feed in its head.
    let named = vendor(&[
        (
            "/",
            r#"<link rel="alternate" type="application/atom+xml" href="/news.atom">"#,
        ),
        (
            "/news.atom",
            r#"<feed xmlns="http://www.w3.org/2005/Atom"></feed>"#,
        ),
    ])
    .await?;
    let found = c
        .ok("POST", "/api/v2/outside/look", Some(json!({ "link": named })))
        .await?;
    assert_eq!(
        (&found["url"], &found["state"]),
        (&json!(format!("{named}/news.atom")), &json!("OK"))
    );

    let none = vendor(&[("/", "Hello")]).await?;
    for link in [none.as_str(), "", "ftp://status.example.org"] {
        let r = c
            .send("POST", "/api/v2/outside/look", Some(json!({ "link": link })))
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{link}: {}", r.body);
    }
    let mut viewer = Client::new(&db, "sam", 3).await?;
    let r = viewer
        .send("POST", "/api/v2/outside/look", Some(json!({ "link": base })))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn them_or_us() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let known = c.ok("GET", "/api/v2/outside/known", None).await?;
    assert!(known.as_array().is_some_and(|k| k.len() > 10));
    let feed = json!({"url": "https://status.example.org/rss", "parts": ["Meetings"]});
    let meet = add(
        &mut c,
        "Example Meet",
        json!({"checks": ["https://meet.example.org/", "https://meet.example.org/join"], "feed": feed,
               "affects": "Meetings", "page": "https://status.example.org/"}),
    )
    .await?;
    let host = c.ok("GET", &format!("/api/v2/hosts/{meet}"), None).await?;
    assert_eq!(
        (&host["dns_name"], &host["check_mode"], &host["kind"]),
        (&json!("meet.example.org"), &json!("none"), &json!("website"))
    );
    let services = c
        .ok("GET", &format!("/api/v2/hosts/{meet}/services"), None)
        .await?;
    let names: Vec<(&Value, &Value)> = services
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| (&s["name"], &s["kind"]))
        .collect();
    assert_eq!(
        json!(names),
        json!([
            ["meet.example.org", "http"],
            ["meet.example.org/join", "http"],
            ["Vendor status", "vendor"]
        ])
    );
    let line = add(&mut c, "Provider A", json!({"checks": ["198.51.100.1"]})).await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    assert_eq!(list[0]["verdict"], json!("unknown"));

    // One problem each: on a server, the service and the line.
    let server: i64 = sqlx::query_scalar(
        "INSERT INTO hosts (name, folder_id, address) VALUES ('fs-01', 1, '10.20.0.9') RETURNING id",
    )
    .fetch_one(db.store.pool())
    .await?;
    for (host, severity) in [(server, "warning"), (meet, "high"), (line, "high")] {
        sqlx::query("INSERT INTO problems (host_id, service, trigger, severity, output, opened_at, last_change_at) VALUES ($1, 'Test', '', $2, '', now(), now())")
            .bind(host)
            .bind(severity)
            .execute(db.store.pool())
            .await?;
    }
    // Hosts in order, and how many are somebody else's.
    let problems = async |c: &mut Client, query: &str| -> Result<(Value, Value)> {
        let page = c
            .ok(
                "GET",
                &format!("/api/v2/problems?own_first=true&sort=host&{query}"),
                None,
            )
            .await?;
        let hosts: Vec<&Value> = page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| &p["host"]["name"])
            .collect();
        Ok((json!(hosts), page["outside"].clone()))
    };

    let verdicts = |list: &Value| json!([list[0]["verdict"], list[1]["verdict"]]);
    says(&c, line, "198.51.100.1", "OK", "OK: fine.").await?;
    says(&c, meet, "meet.example.org/join", "OK", "OK: fine.").await?;
    says(&c, meet, "meet.example.org", "CRITICAL", "CRITICAL: No answer.").await?;
    says(&c, meet, "Vendor status", "OK", "OK: They report no trouble.").await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    assert_eq!(verdicts(&list), json!(["unclear", "fine"]));
    assert_eq!(list[0]["open"][0]["severity"], json!("high"));
    assert_eq!(list[0]["open"][0]["by"], Value::Null);
    assert_eq!(
        problems(&mut c, "").await?,
        (json!(["fs-01", "Example Meet", "Provider A"]), json!({"high": 2}))
    );
    assert_eq!(
        problems(&mut c, "outside=false").await?,
        (json!(["fs-01"]), json!({}))
    );
    assert_eq!(
        problems(&mut c, "outside=true").await?.0,
        json!(["Example Meet", "Provider A"])
    );
    assert_eq!(
        (&list[0]["others"], &list[0]["others_failing"], &list[0]["since"]),
        (&json!(1), &json!(0), &json!(1_798_200_000))
    );
    let day = list[0]["day"].as_array().cloned().unwrap_or_default();
    assert_eq!(day.last().map(|p| p["state"].clone()), Some(json!("CRITICAL")));

    says(&c, line, "198.51.100.1", "CRITICAL", "CRITICAL: lost.").await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    assert_eq!(verdicts(&list), json!(["us", "us"]));
    // Then they are ours too.
    assert_eq!(
        problems(&mut c, "outside=false").await?,
        (json!(["Example Meet", "fs-01", "Provider A"]), json!({}))
    );

    says(
        &c,
        meet,
        "Vendor status",
        "WARNING",
        "WARNING: They report: slow.",
    )
    .await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    // Nothing else is left to compare the line with.
    assert_eq!(verdicts(&list), json!(["them", "unclear"]));
    assert_eq!(list[0]["theirs"]["says"], json!("WARNING: They report: slow."));

    // Turned off, it says nothing.
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{meet}/state"),
        Some(json!({"state": "disabled"})),
    )
    .await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    assert_eq!(verdicts(&list), json!(["unknown", "unclear"]));
    Ok(())
}

#[tokio::test]
async fn what_can_be_entered_and_who_may() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    for (field, body) in [
        ("checks", json!({})),
        ("checks", json!({"checks": ["not an address"]})),
        ("checks", json!({"checks": ["ftp://example.org"]})),
        (
            "page",
            json!({"checks": ["192.0.2.1"], "page": "javascript:alert(1)"}),
        ),
        (
            "affects",
            json!({"checks": ["192.0.2.1"], "affects": "x".repeat(201)}),
        ),
        ("services.0.params.url", json!({"feed": {"url": "nothing"}})),
    ] {
        let mut body = body;
        body["name"] = json!("Example");
        body["folder_id"] = json!(1);
        let r = c.send("POST", "/api/v2/outside", Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {}", r.body);
        assert!(
            r.body["error"]["fields"].get(field).is_some(),
            "{field}: {}",
            r.body
        );
    }
    let id = add(&mut c, "Example", json!({"checks": ["192.0.2.1"]})).await?;
    let path = format!("/api/v2/outside/{id}");
    c.ok("PUT", &path, Some(json!({"affects": "Phones", "page": ""})))
        .await?;
    let list = c.ok("GET", "/api/v2/outside", None).await?;
    assert_eq!(list[0]["affects"], json!("Phones"));

    let mut viewer = Client::new(&db, "sam", 3).await?;
    assert_eq!(
        viewer.ok("GET", "/api/v2/outside", None).await?[0]["host"]["id"],
        json!(id)
    );
    for (method, path) in [
        ("PUT", path.as_str()),
        ("DELETE", path.as_str()),
        ("POST", "/api/v2/outside"),
    ] {
        let body = json!({"name": "x", "folder_id": 1, "checks": ["192.0.2.2"]});
        let body = if method == "PUT" { json!({}) } else { body };
        let r = viewer.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let site = c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Annex", "site": {}})),
        )
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'sam'",
    )
    .bind(site)
    .execute(c.state.store.pool())
    .await?;
    assert_eq!(viewer.ok("GET", "/api/v2/outside", None).await?, json!([]));

    // The host stays.
    c.ok("DELETE", &path, None).await?;
    assert_eq!(c.ok("GET", "/api/v2/outside", None).await?, json!([]));
    c.ok("GET", &format!("/api/v2/hosts/{id}"), None).await?;
    let r = c.send("DELETE", &path, None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM config_changes WHERE object_type = 'outside_service' ORDER BY id",
    )
    .fetch_all(c.state.store.pool())
    .await?;
    assert_eq!(actions, ["create", "update", "delete"]);
    Ok(())
}

#[tokio::test]
async fn the_check_reads_the_feed() -> Result<()> {
    use sentinel_server::scheduler::{CheckId, CheckSpec, Probe, ProbeKind};
    let base = vendor(&[("/summary.json", SUMMARY), ("/other", "Hello")]).await?;
    let check = sentinel_server::outside::check::Vendor::default();
    let mut said = Vec::new();
    for params in [
        json!({"url": format!("{base}/summary.json")}),
        json!({"url": format!("{base}/summary.json"), "parts": ["Chat"]}),
        json!({"url": format!("{base}/other")}),
        json!({"url": format!("{base}/gone")}),
        json!({"url": "http://127.0.0.1:1/"}),
    ] {
        let spec = CheckSpec {
            id: CheckId::Service(1),
            host_id: 1,
            service: "Vendor status".to_owned(),
            kind: ProbeKind::Vendor,
            target: None,
            params,
            secrets: json!({}),
            interval: 120,
            retry_interval: 60,
            max_attempts: 3,
            device: None,
        };
        said.push(check.run(&spec, std::time::Duration::from_secs(5)).await.output);
    }
    assert_eq!(
        said[..4],
        [
            "WARNING: They report: Meetings partial outage. Some people cannot join.",
            "OK: They report no trouble.",
            "UNKNOWN: This is not a status feed that Sentinel can read.",
            "UNKNOWN: Their status page answered with 404.",
        ]
    );
    assert!(
        said[4].starts_with("UNKNOWN: Their status page: Could not connect"),
        "{}",
        said[4]
    );
    Ok(())
}

#[tokio::test]
async fn the_way_over_time() -> Result<()> {
    use sentinel_store::outside_routes::{self as routes, NewRoute};
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let id = add(
        &mut c,
        "Example Meet",
        json!({"checks": ["meet.example.invalid"]}),
    )
    .await?;
    let path = format!("/api/v2/outside/{id}/route");
    let none = c.ok("GET", &path, None).await?;
    assert_eq!(
        (&none["followed"], &none["points"], &none["error"]),
        (&json!(true), &json!([]), &json!(""))
    );

    // A name that leads nowhere: the page says so.
    sentinel_server::outside::route::follow_all(&c.state.store).await?;
    let tried = c.ok("GET", &path, None).await?;
    assert_ne!(tried["error"], "", "{tried}");
    let mut conn = c.state.store.pool().acquire().await?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    assert_eq!(routes::due(&mut conn, now - 600).await?, []);
    assert_eq!(routes::due(&mut conn, now + 60).await?.len(), 1);

    let step = |number: u8, address: &str, lost: f64, typical: f64| {
        json!({"number": number, "addresses": [address], "name": null, "lost": lost,
               "best": typical, "typical": typical, "worst": typical})
    };
    let way = |second: &str, lost: f64| {
        json!([
            step(1, "10.20.0.1", 0.0, 1.0),
            step(2, second, lost, 9.0),
            step(3, "203.0.113.9", lost, 20.0)
        ])
    };
    // The first is from before the time that is asked for.
    for (ago, second, lost, reached) in [
        (30 * 3600, "198.51.100.1", 0.0, true),
        (3 * 3600, "198.51.100.1", 0.0, true),
        (2 * 3600, "198.51.100.2", 10.0, true),
        (3600, "198.51.100.2", 0.0, false),
    ] {
        let route = NewRoute {
            host_id: id,
            at: now - ago,
            address: "203.0.113.9".parse()?,
            reached,
            steps: &way(second, lost),
        };
        routes::add(&mut conn, &route).await?;
    }
    routes::tried(&mut conn, id, now, "").await?;
    let day = c.ok("GET", &path, None).await?;
    let lost: Vec<&Value> = day["points"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| &p["lost"])
        .collect();
    assert_eq!(lost, [&json!(0.0), &json!(10.0), &json!(100.0)]);
    assert_eq!(day["end_answers"], true);
    assert_eq!(day["error"], "");
    let changes = &day["changes"];
    assert_eq!(changes.as_array().map(Vec::len), Some(1), "{changes}");
    assert_eq!(
        (&changes[0]["step"], &changes[0]["before"], &changes[0]["now"]),
        (&json!(2), &json!("198.51.100.1"), &json!("198.51.100.2"))
    );
    let month = c.ok("GET", &format!("{path}?hours=720"), None).await?;
    assert_eq!(month["step"], 8640);
    assert_eq!(
        c.send("GET", &format!("{path}?hours=721"), None).await?.status,
        422
    );

    let one = c
        .ok("GET", &format!("{path}/{}", changes[0]["route"]), None)
        .await?;
    assert_eq!(
        (&one["reached"], &one["address"]),
        (&json!(true), &json!("203.0.113.9"))
    );
    assert_eq!(
        (&one["steps"][0]["real_loss"], &one["steps"][1]["real_loss"]),
        (&json!(false), &json!(true))
    );

    // Not by way of another host, and not by those who may not see it.
    let other = add(
        &mut c,
        "Example Desk",
        json!({"checks": ["desk.example.invalid"]}),
    )
    .await?;
    let wrong = format!("/api/v2/outside/{other}/route/{}", changes[0]["route"]);
    assert_eq!(c.send("GET", &wrong, None).await?.status, 404);
    let elsewhere = c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"name": "Annex", "parent_id": 1, "site": {}})),
        )
        .await?;
    let mut viewer = Client::new(&db, "sam", 3).await?;
    assert_eq!(viewer.send("GET", &path, None).await?.status, 200);
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'sam'",
    )
    .bind(elsewhere["id"].as_i64())
    .execute(&mut *conn)
    .await?;
    assert_eq!(viewer.send("GET", &path, None).await?.status, 404);
    assert_eq!(
        viewer
            .send("GET", &format!("{path}/{}", changes[0]["route"]), None)
            .await?
            .status,
        404
    );

    // Turned off: it is no longer followed, what is there stays.
    let notes = json!({"affects": "", "page": "", "follow_route": false});
    c.ok("PUT", &format!("/api/v2/outside/{id}"), Some(notes)).await?;
    assert_eq!(c.ok("GET", &path, None).await?["followed"], false);
    assert!(
        routes::due(&mut conn, now + 60)
            .await?
            .iter()
            .all(|d| d.host_id != id)
    );
    Ok(())
}

/// Outside services are kept apart from people's own hosts where hosts are
/// listed and counted, and are still found where one is picked.
#[tokio::test]
async fn kept_apart_from_own_hosts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let own = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"name": "core-sw-01", "address": "10.20.0.1", "check_mode": "icmp"})),
        )
        .await?;
    let meet = add(
        &mut c,
        "Example Meet",
        json!({"checks": ["https://meet.example.org/"]}),
    )
    .await?;
    let other = add(
        &mut c,
        "Example Desk",
        json!({"checks": ["https://desk.example.org/"]}),
    )
    .await?;
    says(&c, meet, "meet.example.org", "CRITICAL", "CRITICAL: No answer.").await?;
    says(&c, other, "desk.example.org", "OK", "OK: fine.").await?;

    async fn names(c: &mut Client, path: &str) -> Result<Value> {
        let page = c.ok("GET", path, None).await?;
        let rows = page["items"].as_array().cloned().unwrap_or_default();
        assert_eq!(page["total"], json!(rows.len()), "{path}");
        Ok(rows.iter().map(|r| r["name"].clone()).collect())
    }
    let own_only = names(&mut c, "/api/v2/status/hosts?sort=name&outside=false").await?;
    assert!(own_only.as_array().is_some_and(|n| n.contains(&own["name"])));
    assert!(!own_only.to_string().contains("Example"), "{own_only}");
    assert_eq!(
        names(&mut c, "/api/v2/status/hosts?sort=name&outside=true").await?,
        json!(["Example Desk", "Example Meet"])
    );
    // Where one is picked, nothing is left out.
    assert_eq!(
        names(&mut c, "/api/v2/status/hosts?q=example&sort=name").await?,
        json!(["Example Desk", "Example Meet"])
    );
    let services = names(&mut c, "/api/v2/status/services?outside=false").await?;
    assert!(!services.to_string().contains("example.org"), "{services}");
    assert_eq!(
        names(
            &mut c,
            &format!("/api/v2/status/services?outside=true&host_id={meet}")
        )
        .await?,
        json!(["meet.example.org"])
    );

    let figures = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(figures["outside"], json!({"ok": 1, "trouble": 1}));
    let sum = |of: &Value| -> i64 {
        of.as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(Value::as_i64)
            .sum()
    };
    let own_hosts = own_only.as_array().map_or(0, Vec::len);
    assert_eq!(usize::try_from(sum(&figures["hosts"]))?, own_hosts);
    assert_eq!(
        usize::try_from(sum(&figures["services"]))?,
        services.as_array().map_or(0, Vec::len)
    );
    assert_eq!(
        figures["availability"]["sites"][0]["hosts"],
        json!(1),
        "{figures}"
    );
    let folders = c.ok("GET", "/api/v2/folders", None).await?;
    assert_eq!(folders[0]["hosts"], json!(own_hosts));
    let board = c.ok("GET", "/api/v2/surveillance", None).await?;
    let cells = board["sites"][0]["cells"].as_array().cloned().unwrap_or_default();
    assert_eq!(
        cells.iter().filter_map(|x| x["hosts"].as_i64()).sum::<i64>(),
        1,
        "{board}"
    );

    // Taken off that page, it is one of their own.
    c.ok("DELETE", &format!("/api/v2/outside/{meet}"), None).await?;
    let own_only = names(&mut c, "/api/v2/status/hosts?outside=false").await?;
    assert!(own_only.to_string().contains("Example Meet"), "{own_only}");
    Ok(())
}

/// A vendor's page that refuses a program works (Outlook: 417).
#[tokio::test]
async fn a_page_that_refuses_programs_is_an_answer() -> Result<()> {
    const GOOD: &str = "200-399,401,403,405,406,417,429";
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let known = c.ok("GET", "/api/v2/outside/known", None).await?;
    let pages: Vec<(String, String)> = known
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| Some((k["name"].as_str()?.to_owned(), k["checks"].as_array()?)))
        .flat_map(|(name, checks)| {
            let urls = checks
                .iter()
                .filter_map(Value::as_str)
                .filter(|u| u.contains("://"));
            urls.map(|u| (name.clone(), u.to_owned())).collect::<Vec<_>>()
        })
        .collect();
    let mut hosts = Vec::new();
    for (i, (_, url)) in pages.iter().enumerate() {
        hosts.push(add(&mut c, &format!("Vendor {i}"), json!({"checks": [url]})).await?);
    }
    let params = async || -> Result<Vec<Value>> {
        Ok(
            sqlx::query_scalar("SELECT params FROM services WHERE kind = 'http' ORDER BY host_id")
                .fetch_all(db.store.pool())
                .await?,
        )
    };
    for ((_, url), p) in pages.iter().zip(params().await?) {
        assert_eq!(p, json!({"url": url, "status_codes": GOOD}));
    }

    // As they were added before; a person changed the first one.
    sqlx::query("UPDATE services SET params = params - 'status_codes' WHERE kind = 'http'")
        .execute(db.store.pool())
        .await?;
    sqlx::query("UPDATE services SET params = params || '{\"status_codes\": \"200\"}' WHERE host_id = $1 AND kind = 'http'")
        .bind(hosts[0])
        .execute(db.store.pool())
        .await?;
    sqlx::raw_sql(include_str!("../../../migrations/0156_outside_answers.sql"))
        .execute(db.store.pool())
        .await?;
    for (i, ((name, url), p)) in pages.iter().zip(params().await?).enumerate() {
        let want = match (i, name.as_str()) {
            (0, _) => json!("200"),
            // Joined the list together with this migration.
            (_, "GoDaddy") => Value::Null,
            _ => json!(GOOD),
        };
        assert_eq!((&p["url"], &p["status_codes"]), (&json!(url), &want));
    }
    Ok(())
}
