//! One outage is one alert (phase 2, C3): host parents, UNREACHABLE,
//! symptoms, and when people are told, against a test database (they skip
//! without one; see `scripts/test-db.sh`).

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
use sentinel_server::downtime;
use sentinel_server::ingest::{CheckResult, Judge, Verdict};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_state::{HostState, ServiceState};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::neighbors::{self, Heard};
use sentinel_store::telling;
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

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

async fn host(c: &mut Client, name: &str, parents: &[i64]) -> Result<i64> {
    let body = json!({"folder_id": 1, "name": name, "check_mode": "icmp", "address": "10.20.1.5"});
    let host = id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?);
    if !parents.is_empty() {
        let body = json!({"parents": parents});
        c.ok("PUT", &format!("/api/v2/hosts/{host}/relatives"), Some(body))
            .await?;
    }
    Ok(host)
}

async fn result(db: &TestDb, host_id: i64, service: &str, at: i64, verdict: Verdict) -> Result<()> {
    let r = CheckResult {
        host_id,
        service: service.to_owned(),
        at,
        verdict,
        output: "No answer".to_owned(),
        values: vec![],
        // One bad result is enough.
        passive: true,
    };
    Judge::default()
        .result(&db.store, &r)
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    Ok(())
}

async fn down(db: &TestDb, host: i64, at: i64) -> Result<()> {
    result(db, host, "", at, Verdict::Host(HostState::Down)).await
}

async fn up(db: &TestDb, host: i64, at: i64) -> Result<()> {
    result(db, host, "", at, Verdict::Host(HostState::Up)).await
}

/// Problems people heard of, as `host / service`, open or closed.
async fn told(db: &TestDb) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT h.name || CASE WHEN p.service = '' THEN '' ELSE ' / ' || p.service END
         FROM problems p JOIN hosts h ON h.id = p.host_id WHERE p.announced ORDER BY 1",
    )
    .fetch_all(db.store.pool())
    .await?)
}

async fn state(db: &TestDb, host: i64) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT state FROM check_status WHERE host_id = $1 AND service = ''")
            .bind(host)
            .fetch_one(db.store.pool())
            .await?,
    )
}

async fn waiting(db: &TestDb, now: i64) -> Result<Vec<i64>> {
    let mut conn = db.store.pool().acquire().await?;
    let mut w = telling::waiting(&mut conn, now).await?;
    w.sort_unstable();
    Ok(w)
}

const T0: i64 = 1_797_000_000;

#[tokio::test]
async fn one_outage_is_one_alert() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let access = host(&mut c, "access-sw-01", &[core]).await?;
    let nas = host(&mut c, "nas-01", &[access]).await?;
    let web = json!({"name": "Web", "kind": "tcp", "params": {"port": 443}});
    c.ok("POST", &format!("/api/v2/hosts/{nas}/services"), Some(web))
        .await?;
    for h in [core, access, nas] {
        up(&db, h, T0).await?;
    }
    result(&db, nas, "Web", T0, Verdict::Service(ServiceState::Ok)).await?;

    // The switch at the top dies. What is behind it is checked first: it
    // waits for a word from what it depends on, which is checked at once.
    result(&db, nas, "Web", T0 + 60, Verdict::Service(ServiceState::Critical)).await?;
    down(&db, nas, T0 + 61).await?;
    down(&db, access, T0 + 62).await?;
    assert_eq!(told(&db).await?, Vec::<String>::new());
    assert!(waiting(&db, T0 + 63).await?.contains(&core));

    down(&db, core, T0 + 65).await?;
    assert_eq!(told(&db).await?, ["core-sw-01"]);
    // Checked again, the others say why.
    down(&db, access, T0 + 120).await?;
    down(&db, nas, T0 + 121).await?;
    assert_eq!(state(&db, access).await?, "UNREACHABLE");
    assert_eq!(state(&db, nas).await?, "UNREACHABLE");
    for t in [T0 + 135, T0 + 600, T0 + 86_400] {
        assert_eq!(downtime::tick(&db.store, t - 15, t).await?, 0);
    }
    assert_eq!(told(&db).await?, ["core-sw-01"]);
    assert_eq!(waiting(&db, T0 + 600).await?, Vec::<i64>::new());

    // Only the cause, and what it causes.
    let p = c.ok("GET", "/api/v2/problems?symptoms=false", None).await?;
    assert_eq!(p["total"], 1, "{p}");
    let root = &p["items"][0];
    assert_eq!(root["host"]["name"], "core-sw-01");
    assert_eq!(
        (&root["symptoms"], &root["hosts_cut_off"]),
        (&json!(3), &json!(2))
    );
    let s = c
        .ok("GET", &format!("/api/v2/problems/{}/symptoms", id(root)), None)
        .await?;
    assert_eq!(s["hosts"][0]["name"], "access-sw-01", "{s}");
    assert_eq!(s["hosts"][1]["name"], "nas-01");
    assert_eq!(s["problems"].as_array().map(Vec::len), Some(3));
    let p = c.ok("GET", "/api/v2/problems?symptoms=true&q=Web", None).await?;
    assert_eq!(p["items"][0]["root"]["host"]["name"], "core-sw-01", "{p}");
    let e = c
        .ok(
            "GET",
            &format!("/api/v2/problems/{}/events", id(&p["items"][0])),
            None,
        )
        .await?;
    assert_eq!(e[1]["kind"], "symptom", "{e}");

    // It is back. The others are asked again before anybody hears of them:
    // one is fine, one is really broken.
    let back = T0 + 90_000;
    up(&db, core, back).await?;
    downtime::tick(&db.store, back, back + 5).await?;
    assert_eq!(told(&db).await?, ["core-sw-01"]);
    assert!(waiting(&db, back + 5).await?.contains(&access));
    up(&db, access, back + 10).await?;
    up(&db, nas, back + 11).await?;
    downtime::tick(&db.store, back + 5, back + 15).await?;
    assert_eq!(told(&db).await?, ["core-sw-01"], "its service is asked too");
    result(
        &db,
        nas,
        "Web",
        back + 20,
        Verdict::Service(ServiceState::Critical),
    )
    .await?;
    assert_eq!(told(&db).await?, ["core-sw-01", "nas-01 / Web"]);
    db.drop_db().await?;
    Ok(())
}

/// A website on the internet has no check of its host. Its checks wait for the
/// firewall in front, whichever fails first.
#[tokio::test]
async fn checks_without_a_host_check_wait_for_the_parents() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let fw = host(&mut c, "fw-hq-01", &[]).await?;
    let body =
        json!({"folder_id": 1, "name": "Example mail", "check_mode": "none", "address": "203.0.113.9"});
    let mail = id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?);
    let body = json!({"parents": [fw]});
    c.ok("PUT", &format!("/api/v2/hosts/{mail}/relatives"), Some(body))
        .await?;
    let web = json!({"name": "Web", "kind": "tcp", "params": {"port": 443}});
    c.ok("POST", &format!("/api/v2/hosts/{mail}/services"), Some(web))
        .await?;
    let critical = Verdict::Service(sentinel_state::ServiceState::Critical);
    up(&db, fw, T0).await?;

    // The website is found first: it waits, and the firewall is asked.
    result(&db, mail, "Web", T0 + 30, critical).await?;
    assert!(told(&db).await?.is_empty());
    assert!(waiting(&db, T0 + 30).await?.contains(&fw));
    down(&db, fw, T0 + 31).await?;
    assert_eq!(told(&db).await?, ["fw-hq-01"]);

    // Back, and the website is still broken: now it is its own problem.
    up(&db, fw, T0 + 60).await?;
    assert_eq!(told(&db).await?, ["fw-hq-01"]);
    result(&db, mail, "Web", T0 + 61, critical).await?;
    assert_eq!(told(&db).await?, ["Example mail / Web", "fw-hq-01"]);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn nothing_waits_for_ever_and_one_way_in_is_enough() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let one = host(&mut c, "core-sw-01", &[]).await?;
    let two = host(&mut c, "core-sw-02", &[]).await?;
    let nas = host(&mut c, "nas-01", &[one, two]).await?;
    for h in [one, two, nas] {
        up(&db, h, T0).await?;
    }
    // One of two is down: the other way works, so it is down itself.
    down(&db, one, T0 + 60).await?;
    up(&db, two, T0 + 61).await?;
    down(&db, nas, T0 + 61).await?;
    assert_eq!(state(&db, nas).await?, "DOWN");
    assert_eq!(told(&db).await?, ["core-sw-01", "nas-01"]);
    // Both: known already, and now a symptom.
    down(&db, two, T0 + 120).await?;
    down(&db, nas, T0 + 121).await?;
    assert_eq!(state(&db, nas).await?, "UNREACHABLE");
    let p = c.ok("GET", "/api/v2/problems?symptoms=true", None).await?;
    assert_eq!(p["items"][0]["host"]["name"], "nas-01", "{p}");

    // Nobody checks the parents any more: told after five minutes.
    for h in [one, two, nas] {
        up(&db, h, T0 + 200).await?;
    }
    let before = told(&db).await?.len();
    down(&db, nas, T0 + 300).await?;
    downtime::tick(&db.store, T0 + 300, T0 + 599).await?;
    assert_eq!(told(&db).await?.len(), before);
    downtime::tick(&db.store, T0 + 599, T0 + 600).await?;
    assert_eq!(told(&db).await?.len(), before + 1);

    // A paused parent says nothing.
    for h in [one, two, nas] {
        up(&db, h, T0 + 700).await?;
    }
    for h in [one, two] {
        let off = json!({"state": "paused", "note": "Moving"});
        c.ok("POST", &format!("/api/v2/hosts/{h}/state"), Some(off))
            .await?;
    }
    down(&db, nas, T0 + 760).await?;
    assert_eq!(state(&db, nas).await?, "DOWN");
    assert_eq!(told(&db).await?.len(), before + 2);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn parents_are_set_by_hand_without_loops() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let access = host(&mut c, "access-sw-01", &[core]).await?;
    let nas = host(&mut c, "nas-01", &[access]).await?;
    for parents in [json!([nas]), json!([core]), json!([999])] {
        let r = c
            .send(
                "PUT",
                &format!("/api/v2/hosts/{core}/relatives"),
                Some(json!({"parents": parents})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    // From the switch's side, all at once.
    let v = c
        .ok(
            "PUT",
            &format!("/api/v2/hosts/{core}/relatives"),
            Some(json!({"children": [nas, access]})),
        )
        .await?;
    assert_eq!(v["children"].as_array().map(Vec::len), Some(2), "{v}");
    let v = c
        .ok("GET", &format!("/api/v2/hosts/{nas}/relatives"), None)
        .await?;
    assert_eq!(v["parents"][0]["name"], "access-sw-01", "{v}");
    assert_eq!(v["parents"][1]["name"], "core-sw-01");
    // A copy is reached the same way.
    let copy = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{nas}/clone"),
            Some(json!({"name": "nas-02", "address": "10.20.1.6"})),
        )
        .await?;
    let copy = copy["host"]["id"].as_i64().unwrap_or_else(|| id(&copy));
    let v = c
        .ok("GET", &format!("/api/v2/hosts/{copy}/relatives"), None)
        .await?;
    assert_eq!(v["parents"].as_array().map(Vec::len), Some(2), "{v}");
    let log = c.ok("GET", "/api/v2/audit?kind=hosts", None).await?;
    assert!(log.to_string().contains("parents"), "{log}");
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn choices_leave_out_loops_and_hosts_behind_another() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let access = host(&mut c, "access-sw-01", &[core]).await?;
    let other = host(&mut c, "access-sw-02", &[core]).await?;
    let nas = host(&mut c, "nas-01", &[access, other]).await?;
    let printer = host(&mut c, "print-01", &[other]).await?;
    host(&mut c, "new-01", &[]).await?;

    let v = c
        .ok("GET", &format!("/api/v2/hosts/{access}/relatives/choices"), None)
        .await?;
    assert_eq!(v["not_parents"], json!([access, nas]), "{v}");
    assert_eq!(v["not_children"], json!([core, access]), "{v}");
    // Not the NAS, which is behind this one too, nor the host with no parent.
    assert_eq!(
        v["elsewhere"],
        json!([
            {"id": other, "behind": ["core-sw-01"]},
            {"id": printer, "behind": ["access-sw-02"]},
        ]),
        "{v}"
    );

    let v = c
        .ok("GET", &format!("/api/v2/hosts/{core}/relatives/choices"), None)
        .await?;
    assert_eq!(
        v["not_parents"],
        json!([core, access, other, nas, printer]),
        "{v}"
    );
    assert_eq!(
        v["elsewhere"][0],
        json!({"id": nas, "behind": ["access-sw-01", "access-sw-02"]}),
        "{v}"
    );
    let r = c
        .send("GET", "/api/v2/hosts/999999/relatives/choices", None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn services_depend_on_services_and_alerts_can_be_off() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let srv = host(&mut c, "app-01", &[]).await?;
    let mut ids = Vec::new();
    for name in ["Database", "Web"] {
        let body = json!({"name": name, "kind": "tcp", "params": {"port": 443}});
        let s = c
            .ok("POST", &format!("/api/v2/hosts/{srv}/services"), Some(body))
            .await?;
        ids.push(id(&s));
    }
    let (database, web) = (ids[0], ids[1]);
    let on = |id: i64| Some(json!({"depends_on": [id]}));
    let path = format!("/api/v2/services/{web}/dependencies");
    let v = c.ok("PUT", &path, on(database)).await?;
    assert_eq!(v["depends_on"][0]["name"], "Database", "{v}");
    for (s, d) in [(database, web), (web, web), (web, 999)] {
        let r = c
            .send("PUT", &format!("/api/v2/services/{s}/dependencies"), on(d))
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }

    let bad = Verdict::Service(ServiceState::Critical);
    let good = Verdict::Service(ServiceState::Ok);
    up(&db, srv, T0).await?;
    for s in ["Database", "Web"] {
        result(&db, srv, s, T0, good).await?;
    }
    // The one that depends on it is found first, and waits.
    up(&db, srv, T0 + 60).await?;
    result(&db, srv, "Web", T0 + 60, bad).await?;
    assert_eq!(told(&db).await?, Vec::<String>::new());
    result(&db, srv, "Database", T0 + 60, bad).await?;
    downtime::tick(&db.store, T0 + 60, T0 + 75).await?;
    assert_eq!(told(&db).await?, ["app-01 / Database"]);
    let p = c.ok("GET", "/api/v2/problems?symptoms=true", None).await?;
    assert_eq!(p["items"][0]["service"], "Web", "{p}");
    // The database is back, the web server is not.
    up(&db, srv, T0 + 120).await?;
    result(&db, srv, "Database", T0 + 120, good).await?;
    downtime::tick(&db.store, T0 + 75, T0 + 121).await?;
    up(&db, srv, T0 + 180).await?;
    result(&db, srv, "Database", T0 + 180, good).await?;
    result(&db, srv, "Web", T0 + 180, bad).await?;
    assert_eq!(told(&db).await?, ["app-01 / Database", "app-01 / Web"]);

    // Alerts off: checked, and nobody is told until they are on again.
    let quiet = host(&mut c, "lab-01", &[]).await?;
    let path = format!("/api/v2/hosts/{quiet}/alerts");
    c.ok("PUT", &path, Some(json!({"on": false}))).await?;
    down(&db, quiet, T0 + 200).await?;
    downtime::tick(&db.store, T0 + 200, T0 + 900).await?;
    assert_eq!(told(&db).await?.len(), 2);
    let h = c.ok("GET", "/api/v2/status/hosts?q=lab", None).await?;
    assert_eq!(
        (&h["items"][0]["alerts"], &h["items"][0]["state"]),
        (&json!(false), &json!("down"))
    );
    c.ok("PUT", &path, Some(json!({"on": true}))).await?;
    downtime::tick(&db.store, T0 + 900, T0 + 915).await?;
    assert_eq!(told(&db).await?.len(), 3);
    db.drop_db().await?;
    Ok(())
}

/// A device hears these others, over LLDP.
async fn hears(db: &TestDb, host: i64, others: &[i64], at: i64) -> Result<()> {
    let all: Vec<Heard> = others
        .iter()
        .map(|o| Heard {
            protocol: "lldp".to_owned(),
            key: format!("host {o}"),
            kind: "switch".to_owned(),
            peer_id: Some(*o),
            ..Heard::default()
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    neighbors::sync(&mut tx, host, &all, true, at).await?;
    tx.commit().await?;
    Ok(())
}

/// Works out links and parents once.
async fn round(db: &TestDb, at: i64) -> Result<()> {
    sentinel_server::connections::work_out(&db.store, at).await?;
    sentinel_server::connections::parents::work_out(&db.store, None, at).await?;
    Ok(())
}

/// The parents of a host, with who says so.
async fn parents_of(c: &mut Client, host: i64) -> Result<Vec<String>> {
    let r = c
        .ok("GET", &format!("/api/v2/hosts/{host}/relatives"), None)
        .await?;
    let all = r["parents"].as_array().into_iter().flatten();
    Ok(all
        .map(|p| {
            format!(
                "{} {}",
                p["name"].as_str().unwrap_or(""),
                p["source"].as_str().unwrap_or("")
            )
        })
        .collect())
}

/// The exit test of phase 2 again: one core down is one alert, with parents
/// that nobody typed in.
#[tokio::test]
async fn parents_are_found_from_links() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let edge = host(&mut c, "edge-sw-01", &[]).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let access = host(&mut c, "access-sw-01", &[]).await?;
    let nas = host(&mut c, "nas-01", &[]).await?;
    sqlx::query("UPDATE hosts SET kind = 'network' WHERE id = ANY($1)")
        .bind(vec![edge, core, access])
        .execute(db.store.pool())
        .await?;
    for h in [edge, core, access, nas] {
        up(&db, h, T0).await?;
    }
    hears(&db, edge, &[core], T0).await?;
    hears(&db, core, &[edge, access], T0).await?;
    hears(&db, access, &[core, nas], T0).await?;

    // Nothing is filled in until it is known where Sentinel is.
    round(&db, T0 + 1).await?;
    let found = c.ok("GET", "/api/v2/parents/found", None).await?;
    assert_eq!(found, json!({"place_known": false, "items": []}));
    let place = c.ok("GET", "/api/v2/system/place", None).await?;
    assert_eq!(place, json!({"host": null, "found_by": null}));
    let r = c
        .send("PUT", "/api/v2/system/place", Some(json!({"host_id": 999_999})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let place = c
        .ok("PUT", "/api/v2/system/place", Some(json!({"host_id": edge})))
        .await?;
    assert_eq!(place["host"]["name"], "edge-sw-01");
    assert_eq!(place["found_by"], "person");

    // Both switches say so: at once. Only the switch hears the NAS: it waits.
    assert_eq!(parents_of(&mut c, edge).await?, Vec::<String>::new());
    assert_eq!(parents_of(&mut c, core).await?, ["edge-sw-01 links"]);
    assert_eq!(parents_of(&mut c, access).await?, ["core-sw-01 links"]);
    assert_eq!(parents_of(&mut c, nas).await?, Vec::<String>::new());
    let found = c.ok("GET", "/api/v2/parents/found", None).await?;
    assert_eq!(found["items"].as_array().map(Vec::len), Some(1), "{found}");
    let one = &found["items"][0];
    assert_eq!(
        (&one["host"]["name"], &one["parent"]["name"]),
        (&json!("nas-01"), &json!("access-sw-01"))
    );
    assert_eq!(
        (&one["source"], &one["basis"]),
        (&json!("links"), &json!("one_end"))
    );
    let all = json!({"items": [{"host_id": nas, "parent_id": access}, {"host_id": nas, "parent_id": core}]});
    let n = c.ok("POST", "/api/v2/parents/found/accept", Some(all)).await?;
    assert_eq!(n["count"], 1, "what does not wait is left out");
    round(&db, T0 + 2).await?;
    assert_eq!(parents_of(&mut c, nas).await?, ["access-sw-01 links"]);

    // The core dies: one alert.
    down(&db, nas, T0 + 61).await?;
    down(&db, access, T0 + 62).await?;
    down(&db, core, T0 + 65).await?;
    // Even the core waits for a word from the one it is behind.
    up(&db, edge, T0 + 66).await?;
    down(&db, access, T0 + 120).await?;
    down(&db, nas, T0 + 121).await?;
    downtime::tick(&db.store, T0 + 65, T0 + 125).await?;
    assert_eq!(told(&db).await?, ["core-sw-01"]);
    for t in [T0 + 135, T0 + 600, T0 + 86_400 * 9] {
        // Nobody hears it any more, and all that stays.
        hears(&db, edge, &[], t).await?;
        round(&db, t).await?;
        assert_eq!(downtime::tick(&db.store, t - 15, t).await?, 0);
    }
    assert_eq!(told(&db).await?, ["core-sw-01"]);
    assert_eq!(state(&db, access).await?, "UNREACHABLE");
    assert_eq!(state(&db, nas).await?, "UNREACHABLE");
    assert_eq!(parents_of(&mut c, core).await?, ["edge-sw-01 links"]);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_person_decides_about_found_parents() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let a = host(&mut c, "sw-01", &[]).await?;
    let b = host(&mut c, "sw-02", &[]).await?;
    sqlx::query("UPDATE hosts SET kind = 'network'")
        .execute(db.store.pool())
        .await?;
    hears(&db, core, &[a, b], T0).await?;
    hears(&db, a, &[core], T0).await?;
    round(&db, T0).await?;
    c.ok("PUT", "/api/v2/system/place", Some(json!({"host_id": core})))
        .await?;
    assert_eq!(parents_of(&mut c, a).await?, ["core-sw-01 links"]);

    // Taken away by hand, and no: neither comes back.
    let none = json!({"parents": []});
    c.ok("PUT", &format!("/api/v2/hosts/{a}/relatives"), Some(none))
        .await?;
    let no = json!({"items": [{"host_id": b, "parent_id": core}]});
    c.ok("POST", "/api/v2/parents/found/decline", Some(no)).await?;
    hears(&db, b, &[core], T0 + 60).await?;
    round(&db, T0 + 60).await?;
    for h in [a, b] {
        assert_eq!(parents_of(&mut c, h).await?, Vec::<String>::new());
    }
    let found = c.ok("GET", "/api/v2/parents/found", None).await?;
    assert_eq!(found["items"], json!([]));

    // Set by hand, against what the links say: it stays, also when the link
    // is gone, and nothing is added to it.
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{b}/relatives"),
        Some(json!({"parents": [a]})),
    )
    .await?;
    sqlx::query("DELETE FROM links").execute(db.store.pool()).await?;
    round(&db, T0 + 120).await?;
    assert_eq!(parents_of(&mut c, b).await?, ["sw-01 person"]);

    // The way to a host that no link leads to.
    let far = host(&mut c, "srv-09", &[]).await?;
    sqlx::query("UPDATE hosts SET address = '10.20.9.1' WHERE id = $1")
        .bind(a)
        .execute(db.store.pool())
        .await?;
    let way = ["10.20.99.1".parse()?, "10.20.9.1".parse()?];
    sentinel_server::connections::parents::propose_traced(&db.store, far, &way, T0).await?;
    round(&db, T0 + 180).await?;
    let found = c.ok("GET", "/api/v2/parents/found", None).await?;
    assert_eq!(found["items"][0]["source"], "traceroute", "{found}");
    assert_eq!(found["items"][0]["basis"], Value::Null);
    let yes = json!({"items": [{"host_id": far, "parent_id": a}]});
    c.ok("POST", "/api/v2/parents/found/accept", Some(yes)).await?;
    round(&db, T0 + 240).await?;
    assert_eq!(parents_of(&mut c, far).await?, ["sw-01 traceroute"]);
    Ok(db.drop_db().await?)
}

/// What is known of the neighbors of a host: name, side, and whether it is set.
async fn around(c: &mut Client, host: i64) -> Result<Vec<String>> {
    let r = c.ok("GET", &format!("/api/v2/hosts/{host}/around"), None).await?;
    let all = r["near"].as_array().into_iter().flatten();
    Ok(all
        .map(|n| {
            let set = if n["set"] == true { " set" } else { "" };
            format!(
                "{} {}{set}",
                n["name"].as_str().unwrap_or(""),
                n["side"].as_str().unwrap_or("?")
            )
        })
        .collect())
}

/// A site behind a VPN: no link leads there from Sentinel. A person says how
/// one device is connected, and the rest follows.
#[tokio::test]
async fn a_person_says_how_a_device_is_connected() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let mut ids = Vec::new();
    for name in ["fw-01", "sw-01", "sw-02", "sw-03", "nas-01"] {
        ids.push(host(&mut c, name, &[]).await?);
    }
    let [fw, sw1, sw2, sw3, nas] = ids[..] else {
        anyhow::bail!("five hosts")
    };
    sqlx::query("UPDATE hosts SET kind = 'network' WHERE id <> $1")
        .bind(nas)
        .execute(db.store.pool())
        .await?;
    hears(&db, fw, &[sw1], T0).await?;
    hears(&db, sw1, &[fw, sw2, nas], T0).await?;
    hears(&db, sw2, &[sw1, sw3], T0).await?;
    hears(&db, sw3, &[sw2], T0).await?;
    round(&db, T0).await?;

    // Nobody can tell which switch is in front.
    assert_eq!(
        around(&mut c, sw1).await?,
        ["fw-01 ?", "sw-02 ?", "nas-01 behind"]
    );
    let put = |first: bool, all: &[(i64, &str)]| {
        let near: Vec<Value> = all
            .iter()
            .map(|(h, s)| json!({"host_id": h, "side": s}))
            .collect();
        Some(json!({"first": first, "near": near}))
    };
    let path = |h: i64| format!("/api/v2/hosts/{h}/around");
    let bad = [
        put(true, &[(fw, "through")]),
        put(false, &[(fw, "through"), (fw, "behind")]),
        put(false, &[(sw1, "behind")]),
        put(false, &[(999_999, "behind")]),
    ];
    for b in bad {
        let r = c.send("PUT", &path(sw1), b).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    c.ok(
        "PUT",
        &path(sw1),
        put(false, &[(fw, "through"), (sw2, "behind"), (nas, "behind")]),
    )
    .await?;
    assert_eq!(
        around(&mut c, sw1).await?,
        ["fw-01 through set", "nas-01 behind set", "sw-02 behind set"]
    );
    // It is kept as something links tell, so that it can move along.
    round(&db, T0 + 60).await?;
    assert_eq!(parents_of(&mut c, sw1).await?, ["fw-01 links"]);
    assert_eq!(parents_of(&mut c, nas).await?, ["sw-01 links"]);
    assert_eq!(parents_of(&mut c, sw3).await?, Vec::<String>::new());

    // The first device at the site: the rest is filled in at once.
    c.ok("PUT", &path(fw), put(true, &[(sw1, "behind")])).await?;
    assert_eq!(parents_of(&mut c, sw3).await?, ["sw-02 links"]);
    let r = c.ok("GET", &path(fw), None).await?;
    assert_eq!(r["first"], true);
    let found = c.ok("GET", "/api/v2/parents/found", None).await?;
    assert_eq!(found["place_known"], true);

    // A loop is refused, and nothing changes.
    let r = c.send("PUT", &path(sw3), put(false, &[(fw, "behind")])).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    // The other way around than the links say: the person's own from now on.
    c.ok("PUT", &path(sw3), put(false, &[(sw2, "neither")])).await?;
    round(&db, T0 + 120).await?;
    assert_eq!(parents_of(&mut c, sw3).await?, Vec::<String>::new());
    assert_eq!(around(&mut c, sw3).await?, ["sw-02 neither set"]);
    // sw-02 is behind sw-01, so sw-01 cannot be behind it by way of sw-03.
    let r = c
        .send(
            "PUT",
            &path(sw3),
            put(false, &[(sw1, "behind"), (sw2, "through")]),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.ok("PUT", &path(sw3), put(false, &[(sw2, "through")])).await?;
    round(&db, T0 + 180).await?;
    assert_eq!(parents_of(&mut c, sw3).await?, ["sw-02 links"]);
    Ok(db.drop_db().await?)
}

/// A device that was only just added has no links yet: what was said of it
/// stays until it is read.
#[tokio::test]
async fn what_is_said_of_a_new_device_stays() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, "core-sw-01", &[]).await?;
    let new = host(&mut c, "sw-01", &[]).await?;
    sqlx::query("UPDATE hosts SET kind = 'network'")
        .execute(db.store.pool())
        .await?;
    let near = json!({"near": [{"host_id": core, "side": "through"}]});
    let path = format!("/api/v2/hosts/{new}/around");
    c.ok("PUT", &path, Some(near)).await?;
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::BIGINT")
        .fetch_one(db.store.pool())
        .await?;
    round(&db, now + 60).await?;
    assert_eq!(parents_of(&mut c, new).await?, ["core-sw-01 links"]);
    hears(&db, new, &[core], now + 120).await?;
    round(&db, now + 120).await?;
    assert_eq!(parents_of(&mut c, new).await?, ["core-sw-01 links"]);
    let links: i64 = sqlx::query_scalar("SELECT count(*) FROM links")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(links, 1);
    Ok(db.drop_db().await?)
}
