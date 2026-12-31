//! Scheduled downtime (phase 2, C1): what it is for, who may plan it, that
//! nobody is told meanwhile and that they are told of what is still broken
//! afterwards, against a test database (they skip without one; see
//! `scripts/test-db.sh`).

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
use sentinel_server::ingest::{CheckResult, Judge, Verdict, rfc3339};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_server::{downtime, triggers};
use sentinel_state::HostState;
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

/// Another person: an Operator who sees only this folder.
async fn operator(c: &Client, folder: i64) -> Result<Client> {
    let pw = SecretString::from(PASSWORD);
    let user = c
        .state
        .accounts
        .create_local(
            &NewAccount {
                username: "annex",
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    let pool = c.state.store.pool();
    sqlx::query("UPDATE user_roles SET role_id = 2 WHERE user_id = $1")
        .bind(user.0.id)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) VALUES ($1, $2)")
        .bind(user.0.id)
        .bind(folder)
        .execute(pool)
        .await?;
    let mut o = Client {
        state: c.state.clone(),
        cookie: String::new(),
    };
    let me = json!({"username": "annex", "password": PASSWORD});
    let r = o.send("POST", "/api/v2/auth/sign-in", Some(me)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(pool)
        .await?;
    Ok(o)
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

fn now() -> i64 {
    sentinel_server::health::now()
}

async fn folder(c: &mut Client, parent: i64, name: &str) -> Result<i64> {
    let body = json!({"parent_id": parent, "name": name, "is_site": true});
    Ok(id(&c.ok("POST", "/api/v2/folders", Some(body)).await?))
}

async fn host(c: &mut Client, name: &str, folder: i64) -> Result<i64> {
    let body = json!({"folder_id": folder, "name": name, "check_mode": "icmp", "address": "10.20.1.5"});
    Ok(id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?))
}

async fn plan(c: &mut Client, targets: Value, from: Option<i64>, until: i64) -> Result<Value> {
    let body = json!({"starts_at": from.map(rfc3339), "ends_at": rfc3339(until),
                      "reason": "Switch upgrade", "targets": targets});
    c.ok("POST", "/api/v2/downtimes", Some(body)).await
}

/// The names of the hosts (and services) a downtime is for.
async fn places(c: &mut Client, downtime: i64) -> Result<Vec<String>> {
    let v = c
        .ok("GET", &format!("/api/v2/downtimes/{downtime}/hosts"), None)
        .await?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let host = p["host"]["name"].as_str().unwrap_or_default();
            match p["service"].as_str().unwrap_or_default() {
                "" => host.to_owned(),
                s => format!("{host} / {s}"),
            }
        })
        .collect())
}

fn down(host_id: i64, at: i64) -> CheckResult {
    CheckResult {
        host_id,
        service: String::new(),
        at,
        verdict: Verdict::Host(HostState::Down),
        output: "No answer".to_owned(),
        values: vec![],
        passive: true,
    }
}

/// (announced, held) of the open problems of a host, by trigger.
async fn told(db: &TestDb, host: i64) -> Result<Vec<(String, bool, bool)>> {
    Ok(sqlx::query_as(
        "SELECT trigger, announced, held FROM problems WHERE host_id = $1 AND closed_at IS NULL ORDER BY trigger",
    )
    .bind(host)
    .fetch_all(db.store.pool())
    .await?)
}

#[tokio::test]
async fn nobody_is_told_until_it_ends() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = host(&mut c, "core-sw-01", 1).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let t0 = now();
    let end = t0 + 3_600;
    let d = plan(&mut c, json!([{"kind": "host", "host_id": sw}]), None, end).await?;
    assert_eq!(d["state"], "active", "{d}");
    assert_eq!(d["targets"][0]["name"], "core-sw-01");
    assert_eq!((&d["hosts"], &d["can_change"]), (&json!(1), &json!(true)));

    // Both go down; only one is told. A trigger's problem waits as well.
    let mut j = Judge::default();
    for h in [sw, nas] {
        j.result(&db.store, &down(h, t0 + 60))
            .await?
            .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    }
    let trigger = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{sw}/triggers"),
            Some(json!({"name": "Quiet", "expression": "nodata(cpu_util, 5m)", "severity": "high"})),
        )
        .await?;
    assert!(trigger["id"].is_i64(), "{trigger}");
    triggers::evaluate_all(&db.store, t0 + 60).await?;
    let held = vec![(String::new(), false, true), ("Quiet".to_owned(), false, true)];
    assert_eq!(told(&db, sw).await?, held);
    assert_eq!(told(&db, nas).await?, vec![(String::new(), true, false)]);

    // The list says so, and can leave them out.
    let p = c.ok("GET", "/api/v2/problems?in_downtime=true", None).await?;
    assert_eq!(p["total"], 2, "{p}");
    assert_eq!(p["items"][0]["downtime"]["id"], d["id"]);
    assert_eq!(p["items"][0]["downtime"]["until"], rfc3339(end));
    assert_eq!(p["items"][0]["opened_in_downtime"], true);
    let p = c.ok("GET", "/api/v2/problems?in_downtime=false", None).await?;
    assert_eq!(p["total"], 1, "{p}");
    assert_eq!(p["items"][0]["host"]["name"], "nas-01");
    assert_eq!(p["items"][0]["downtime"], Value::Null);
    let h = c.ok("GET", "/api/v2/status/hosts?q=core-sw", None).await?;
    assert_eq!(h["items"][0]["in_downtime"], true, "{h}");

    // Nothing changes while it goes on, and when it ends people are told.
    triggers::evaluate_all(&db.store, t0 + 90).await?;
    assert_eq!(downtime::tick(&db.store, t0, t0 + 120).await?, 0);
    assert_eq!(told(&db, sw).await?, held);
    // Only the host: with it down, the trigger's problem is a symptom.
    assert_eq!(downtime::tick(&db.store, end - 5, end).await?, 1);
    assert_eq!(
        told(&db, sw).await?,
        vec![(String::new(), true, false), ("Quiet".to_owned(), false, true)]
    );
    assert_eq!(downtime::tick(&db.store, end, end + 15).await?, 0);

    // Ending one early tells people at once.
    plan(&mut c, json!([{"kind": "host", "host_id": nas}]), None, end).await?;
    assert_eq!(
        told(&db, nas).await?,
        vec![(String::new(), true, false)],
        "known already"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn it_follows_folders_tags_and_services() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = folder(&mut c, 1, "Annex").await?;
    let sw = host(&mut c, "annex-sw-01", annex).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let svc = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{nas}/services"),
            Some(json!({"name": "Web", "kind": "tcp", "params": {"port": 443}})),
        )
        .await?;
    let t0 = now();
    let d = plan(
        &mut c,
        json!([{"kind": "folder", "folder_id": annex}, {"kind": "service", "service_id": id(&svc)}]),
        None,
        t0 + 3_600,
    )
    .await?;
    let d = id(&d);
    assert_eq!(places(&mut c, d).await?, ["annex-sw-01", "nas-01 / Web"]);
    let s = c.ok("GET", "/api/v2/status/services", None).await?;
    assert_eq!(s["items"][0]["in_downtime"], true, "{s}");
    let h = c.ok("GET", "/api/v2/status/hosts?q=nas", None).await?;
    assert_eq!(h["items"][0]["in_downtime"], false, "only its service: {h}");

    // A host that moves in is covered from then on, one that leaves until
    // then; a renamed service stays.
    for (host, to) in [(nas, annex), (sw, 1)] {
        sqlx::query("UPDATE hosts SET folder_id = $2 WHERE id = $1")
            .bind(host)
            .bind(to)
            .execute(db.store.pool())
            .await?;
    }
    downtime::tick(&db.store, t0, t0 + 60).await?;
    let spans: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT h.name, d.service, extract(epoch FROM d.starts_at)::bigint - $1, extract(epoch FROM d.ends_at)::bigint - $1
         FROM downtime_hosts d JOIN hosts h ON h.id = d.host_id ORDER BY h.name, d.service",
    )
    .bind(t0)
    .fetch_all(db.store.pool())
    .await?;
    let near = |v: i64, want: i64| (v - want).abs() <= 5;
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(near(spans[0].2, 0) && near(spans[0].3, 60), "{spans:?}");
    assert!(near(spans[1].2, 60) && near(spans[1].3, 3_600), "{spans:?}");
    assert_eq!(spans[2].1, "Web");

    // Changing what it is for and when.
    let body = json!({"targets": [{"kind": "host", "host_id": sw}], "ends_at": rfc3339(t0 + 7_200)});
    let v = c
        .ok("PATCH", &format!("/api/v2/downtimes/{d}"), Some(body))
        .await?;
    assert_eq!(v["ends_at"], rfc3339(t0 + 7_200));
    assert_eq!(v["targets"].as_array().map(Vec::len), Some(1));
    let r = c
        .send(
            "PATCH",
            &format!("/api/v2/downtimes/{d}"),
            Some(json!({"starts_at": rfc3339(t0 + 60)})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn planned_ended_and_canceled() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = host(&mut c, "core-sw-01", 1).await?;
    let t0 = now();
    let on = json!([{"kind": "host", "host_id": sw}]);
    let later = id(&plan(&mut c, on.clone(), Some(t0 + 600), t0 + 900).await?);
    let active = id(&plan(&mut c, on.clone(), None, t0 + 300).await?);
    let states = |v: &Value| -> Vec<(i64, String)> {
        v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| (id(d), d["state"].as_str().unwrap_or_default().to_owned()))
            .collect()
    };
    let v = c.ok("GET", "/api/v2/downtimes", None).await?;
    assert_eq!(
        states(&v),
        [(active, "active".to_owned()), (later, "upcoming".to_owned())]
    );

    // A problem held in it is told when it ends early.
    let mut j = Judge::default();
    j.result(&db.store, &down(sw, now()))
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    assert_eq!(told(&db, sw).await?, vec![(String::new(), false, true)]);
    let v = c
        .ok("POST", &format!("/api/v2/downtimes/{active}/end"), None)
        .await?;
    assert_eq!((&v["state"], &v["ended_by"]), (&json!("ended"), &json!("noc")));
    assert_eq!(told(&db, sw).await?, vec![(String::new(), true, false)]);
    let v = c
        .ok("POST", &format!("/api/v2/downtimes/{later}/end"), None)
        .await?;
    assert_eq!(v["state"], "canceled");
    let r = c
        .send("POST", &format!("/api/v2/downtimes/{later}/end"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let v = c
        .ok("GET", "/api/v2/downtimes?state=active,upcoming", None)
        .await?;
    assert_eq!(v["total"], 0, "{v}");
    let v = c
        .ok("GET", &format!("/api/v2/downtimes?host_id={sw}&q=upgrade"), None)
        .await?;
    assert_eq!(v["total"], 2, "{v}");

    // By a heading, either way around.
    let first = |v: &Value| id(&v["items"][0]);
    let by_when = "/api/v2/downtimes?state=ended&sort=when";
    let v = c.ok("GET", by_when, None).await?;
    assert_eq!((&v["total"], first(&v)), (&json!(2), active), "{v}");
    let v = c.ok("GET", &format!("{by_when}&dir=desc"), None).await?;
    assert_eq!(first(&v), later, "{v}");
    for wrong in ["sort=ends_at", "sort=for&dir=up"] {
        let r = c.send("GET", &format!("/api/v2/downtimes?{wrong}"), None).await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{wrong}");
    }
    for key in ["reason", "for", "by"] {
        let v = c
            .ok("GET", &format!("/api/v2/downtimes?sort={key}"), None)
            .await?;
        assert_eq!(v["total"], 2, "{key}: {v}");
    }

    // The audit log too, page by page.
    let seqs = |v: &Value| -> Vec<i64> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["seq"].as_i64())
            .collect()
    };
    let log = "/api/v2/audit?sort=at";
    let all = seqs(&c.ok("GET", &format!("{log}&limit=500"), None).await?);
    assert!(all.len() > 3 && all.is_sorted(), "{all:?}");
    let v = c.ok("GET", &format!("{log}&limit=2&offset=1"), None).await?;
    assert_eq!(seqs(&v), all[1..3]);
    let v = c
        .ok("GET", "/api/v2/audit?sort=action&dir=desc&limit=500", None)
        .await?;
    let actions: Vec<&str> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["action"].as_str())
        .collect();
    assert!(actions.is_sorted_by(|a, b| a >= b), "{actions:?}");
    for key in ["who", "object", "from"] {
        c.ok("GET", &format!("/api/v2/audit?sort={key}"), None).await?;
    }
    let r = c.send("GET", "/api/v2/audit?sort=detail", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let bad = json!({"ends_at": rfc3339(t0 - 60), "reason": " ", "targets": on});
    let r = c.send("POST", "/api/v2/downtimes", Some(bad)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    let log = c.ok("GET", "/api/v2/audit?kind=hosts", None).await?;
    let text = log.to_string();
    for a in ["downtime.create", "downtime.end"] {
        assert!(text.contains(a), "{a}: {text}");
    }
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn people_limited_to_a_site_stay_in_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = folder(&mut c, 1, "Annex").await?;
    let sw = host(&mut c, "annex-sw-01", annex).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let mut o = operator(&c, annex).await?;
    let end = now() + 3_600;

    let own = plan(&mut o, json!([{"kind": "folder", "folder_id": annex}]), None, end).await?;
    assert_eq!(own["can_change"], true, "{own}");
    let post = |t: Value| json!({"ends_at": rfc3339(end), "reason": "Work", "targets": [t]});
    // Not there, for them.
    for t in [
        json!({"kind": "host", "host_id": nas}),
        json!({"kind": "folder", "folder_id": 1}),
    ] {
        let r = o.send("POST", "/api/v2/downtimes", Some(post(t))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    // A tag reaches every site.
    let role = json!({"kind": "tag", "group_id": 3, "choice_id": 1});
    let choice: i64 = sqlx::query_scalar("SELECT min(id) FROM tag_choices WHERE group_id = 3")
        .fetch_one(db.store.pool())
        .await?;
    let mut role = role;
    role["choice_id"] = json!(choice);
    let r = o
        .send("POST", "/api/v2/downtimes", Some(post(role.clone())))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let tagged = c.ok("POST", "/api/v2/downtimes", Some(post(role))).await?;
    assert_eq!(tagged["targets"][0]["kind"], "tag", "{tagged}");

    // One for both: they see it and their own host, not the other's name.
    let both = plan(
        &mut c,
        json!([{"kind": "host", "host_id": sw}, {"kind": "host", "host_id": nas}]),
        None,
        end,
    )
    .await?;
    let path = format!("/api/v2/downtimes/{}", id(&both));
    let v = o.ok("GET", &path, None).await?;
    assert_eq!((&v["hosts"], &v["can_change"]), (&json!(1), &json!(false)), "{v}");
    assert!(!v.to_string().contains("nas-01"), "{v}");
    assert_eq!(places(&mut o, id(&both)).await?, ["annex-sw-01"]);
    let r = o.send("POST", &format!("{path}/end"), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let other = plan(&mut c, json!([{"kind": "host", "host_id": nas}]), None, end).await?;
    let path = format!("/api/v2/downtimes/{}", id(&other));
    let r = o.send("GET", &path, None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    db.drop_db().await?;
    Ok(())
}

/// `HH:MM` in UTC.
fn clock(at: i64) -> String {
    rfc3339(at)[11..16].to_owned()
}

/// The day in UTC.
fn day(at: i64) -> String {
    rfc3339(at)[..10].to_owned()
}

fn daily(host: i64, from: i64, to: i64) -> Value {
    json!({"reason": "Nightly backup", "targets": [{"kind": "host", "host_id": host}],
           "repeats": "daily", "from": clock(from), "to": clock(to), "time_zone": "UTC"})
}

/// (series, day, ended) of the downtimes made from series, by start.
async fn made(db: &TestDb) -> Result<Vec<(String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT series_day::text, ended_at IS NOT NULL FROM downtimes WHERE series_day IS NOT NULL ORDER BY starts_at",
    )
    .fetch_all(db.store.pool())
    .await?)
}

const DAY: i64 = 86_400;

#[tokio::test]
async fn it_comes_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    // On the minute, so that clock times are exact.
    let t = now() / 60 * 60;
    let (from, to) = (t + 7_200, t + 10_800);
    let s = c
        .ok("POST", "/api/v2/downtimes/series", Some(daily(nas, from, to)))
        .await?;
    let path = format!("/api/v2/downtimes/series/{}", id(&s));
    assert_eq!((&s["state"], &s["hosts"]), (&json!("upcoming"), &json!(1)), "{s}");
    assert_eq!(s["next"]["day"], day(from));
    assert_eq!(s["next"]["starts_at"], rfc3339(from));
    assert_eq!(s["next"]["ends_at"], rfc3339(to));
    // Ordinary downtimes for a week; a list can leave them out.
    let week: Vec<_> = (0..7).map(|n| (day(from + n * DAY), false)).collect();
    assert_eq!(made(&db).await?, week);
    let l = c.ok("GET", "/api/v2/downtimes", None).await?;
    assert_eq!(l["total"], 7);
    assert_eq!(
        (&l["items"][0]["series_id"], &l["items"][0]["series_day"]),
        (&s["id"], &json!(day(from)))
    );
    assert_eq!(
        c.ok("GET", "/api/v2/downtimes?single=true", None).await?["total"],
        0
    );

    // The first one holds back what goes down in it, and tells at the end.
    downtime::tick(&db.store, t, from + 30).await?;
    let mut j = Judge::default();
    j.result(&db.store, &down(nas, from + 60))
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    assert_eq!(told(&db, nas).await?, vec![(String::new(), false, true)]);
    assert_eq!(downtime::tick(&db.store, to - 5, to).await?, 1);
    // As time goes by, the next ones are made, each once.
    downtime::tick(&db.store, to, to + DAY).await?;
    downtime::tick(&db.store, to, to + DAY).await?;
    let made_now = made(&db).await?;
    assert_eq!(made_now.len(), 9, "{made_now:?}");
    assert_eq!(made_now[8].0, day(from + 8 * DAY));

    // The calendar goes further than that.
    let query = |a: i64, b: i64| format!("/api/v2/downtimes/calendar?from={}&to={}", rfc3339(a), rfc3339(b));
    let cal = c.ok("GET", &query(t, t + 30 * DAY), None).await?;
    let items = cal["items"].as_array().cloned().unwrap_or_default();
    assert_eq!((items.len(), &cal["more"]), (30, &json!(false)));
    assert!(items[8]["id"].is_i64() && items[9]["id"].is_null(), "{cal}");
    assert_eq!(items[29]["starts_at"], rfc3339(from + 29 * DAY));
    assert_eq!(items[29]["targets"][0]["name"], "nas-01");
    let r = c.send("GET", &query(t, t + 101 * DAY), None).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Skipping one of each kind, and taking it back.
    for n in [3, 20] {
        let skip = format!("{path}/days/{}", day(from + n * DAY));
        c.ok("PUT", &skip, Some(json!({"skipped": true}))).await?;
        let state = |cal: &Value| cal["items"][usize::try_from(n).unwrap_or(0)]["state"].clone();
        let cal = c.ok("GET", &query(t, t + 30 * DAY), None).await?;
        assert_eq!(state(&cal), "canceled", "{n}");
        assert_eq!(cal["items"].as_array().map(Vec::len), Some(30));
        c.ok("PUT", &skip, Some(json!({"skipped": false}))).await?;
        let cal = c.ok("GET", &query(t, t + 30 * DAY), None).await?;
        assert_eq!(state(&cal), "upcoming", "{n}");
    }
    // The next time looks past skipped ones; ending the downtime itself
    // skips it too.
    let first = c.ok("GET", "/api/v2/downtimes?limit=1", None).await?["items"][0].clone();
    c.ok("POST", &format!("/api/v2/downtimes/{}/end", id(&first)), None)
        .await?;
    let s = c.ok("GET", &path, None).await?;
    assert_eq!(s["next"]["day"], day(from + DAY));

    // A change makes the coming ones again, but keeps what was skipped.
    // Ten minutes earlier or later, on the same day.
    let moved = if day(from + 600) == day(from) { 600 } else { -600 };
    let mut other = daily(nas, from + moved, to + moved);
    other["last_day"] = json!(day(from + moved + 4 * DAY));
    let s = c.ok("PUT", &path, Some(other.clone())).await?;
    assert_eq!(s["next"]["starts_at"], rfc3339(from + moved + DAY), "{s}");
    let after = made(&db).await?;
    assert_eq!(after.len(), 5, "{after:?}");
    assert_eq!(after[0], (day(from), true));

    // It has to come back at least once.
    other["repeats"] = json!("weekly");
    other["last_day"] = json!(day(from + DAY));
    other["days"] = json!([]);
    let r = c.send("PUT", &path, Some(other)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["error"]["fields"]["days"].is_string(), "{}", r.body);

    // Ended, it is gone from the list of those that come back.
    let s = c.ok("POST", &format!("{path}/end"), None).await?;
    assert_eq!(
        (&s["state"], &s["ended_by"], &s["next"]),
        (&json!("ended"), &json!("noc"), &Value::Null)
    );
    assert_eq!(made(&db).await?, [(day(from), true)]);
    assert_eq!(c.ok("GET", "/api/v2/downtimes/series", None).await?, json!([]));
    let ended = c.ok("GET", "/api/v2/downtimes/series?ended=true", None).await?;
    assert_eq!(id(&ended[0]), id(&s));
    let r = c.send("POST", &format!("{path}/end"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let log: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit_log WHERE action LIKE 'downtime_series.%' ORDER BY chain_seq",
    )
    .fetch_all(db.store.pool())
    .await?;
    let expected = ["create", "skip", "unskip", "skip", "unskip", "update", "end"];
    assert_eq!(log, expected.map(|a| format!("downtime_series.{a}")));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn one_that_goes_on_stays_when_the_series_changes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let t = now() / 60 * 60;
    // Began a minute ago, so it holds from now on at once.
    let mut body = daily(nas, t - 60, t + 3_600);
    body["first_day"] = json!(day(t - DAY));
    let s = c.ok("POST", "/api/v2/downtimes/series", Some(body)).await?;
    let path = format!("/api/v2/downtimes/series/{}", id(&s));
    assert_eq!(s["state"], "active", "{s}");
    let one = format!("/api/v2/downtimes/{}", s["active_id"]);
    let d = c.ok("GET", &one, None).await?;
    assert!(d["starts_at"].as_str() >= Some(&rfc3339(t)), "{d}");

    let r = c
        .send(
            "PUT",
            &format!("{path}/days/{}", day(t - 60)),
            Some(json!({"skipped": true})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    c.ok("PUT", &path, Some(daily(nas, t + 7_200, t + 9_000))).await?;
    let same = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&same["state"], &same["ends_at"]),
        (&json!("active"), &d["ends_at"])
    );
    c.ok("POST", &format!("{path}/end"), None).await?;
    assert_eq!(c.ok("GET", &one, None).await?["state"], "active");
    // The summary counts it, with what it held back.
    let sum = c.ok("GET", "/api/v2/downtimes/summary?days=7", None).await?;
    assert_eq!(
        sum,
        json!({"days": 7, "downtimes": 1, "problems": 0, "told_after": 0})
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_summary_says_what_was_held_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (a, b) = (host(&mut c, "nas-01", 1).await?, host(&mut c, "nas-02", 1).await?);
    let t0 = now();
    for h in [a, b] {
        plan(&mut c, json!([{"kind": "host", "host_id": h}]), None, t0 + 3_600).await?;
    }
    let mut j = Judge::default();
    for h in [a, b] {
        j.result(&db.store, &down(h, t0 + 1))
            .await?
            .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    }
    let up = CheckResult {
        verdict: Verdict::Host(HostState::Up),
        ..down(b, t0 + 2)
    };
    j.result(&db.store, &up)
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    let sum = c.ok("GET", "/api/v2/downtimes/summary", None).await?;
    assert_eq!(
        sum,
        json!({"days": 30, "downtimes": 2, "problems": 2, "told_after": 0})
    );
    // Both end: only the one still broken is told.
    let l = c.ok("GET", "/api/v2/downtimes", None).await?;
    sqlx::query("UPDATE problems SET opened_at = opened_at - interval '1 minute'")
        .execute(db.store.pool())
        .await?;
    for d in l["items"].as_array().into_iter().flatten() {
        c.ok("POST", &format!("/api/v2/downtimes/{}/end", id(d)), None)
            .await?;
    }
    downtime::tick(&db.store, t0, now() + 15).await?;
    let sum = c.ok("GET", "/api/v2/downtimes/summary", None).await?;
    assert_eq!(
        (&sum["problems"], &sum["told_after"]),
        (&json!(2), &json!(1)),
        "{sum}"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn recurring_ones_respect_sites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = folder(&mut c, 1, "Annex").await?;
    let mine = host(&mut c, "annex-sw-01", annex).await?;
    let theirs = host(&mut c, "core-sw-01", 1).await?;
    let t = now() / 60 * 60;
    let of = |targets: Value| {
        let mut b = daily(0, t + 7_200, t + 10_800);
        b["targets"] = targets;
        b
    };
    let both = c
        .ok(
            "POST",
            "/api/v2/downtimes/series",
            Some(of(
                json!([{"kind": "host", "host_id": mine}, {"kind": "host", "host_id": theirs}]),
            )),
        )
        .await?;
    c.ok(
        "POST",
        "/api/v2/downtimes/series",
        Some(daily(theirs, t + 7_200, t + 10_800)),
    )
    .await?;
    // One site's: the series, and the times it made.
    for (folder, series, times) in [(annex, 1, 7), (1, 2, 14), (999, 0, 0)] {
        let l = c
            .ok(
                "GET",
                &format!("/api/v2/downtimes/series?folder_id={folder}"),
                None,
            )
            .await?;
        assert_eq!(l.as_array().map(Vec::len), Some(series), "{l}");
        let l = c
            .ok("GET", &format!("/api/v2/downtimes?folder_id={folder}"), None)
            .await?;
        assert_eq!(l["total"], times, "{l}");
    }
    let mut o = operator(&c, annex).await?;
    let l = o.ok("GET", "/api/v2/downtimes?folder_id=1", None).await?;
    assert_eq!(l["total"], 7, "{l}");
    // Only what touches their site, without the names of the rest.
    let l = o.ok("GET", "/api/v2/downtimes/series", None).await?;
    assert_eq!(l.as_array().map(Vec::len), Some(1), "{l}");
    assert_eq!((&l[0]["hosts"], &l[0]["can_change"]), (&json!(1), &json!(false)));
    assert_eq!(l[0]["targets"][1]["name"], "Something outside your sites");
    let cal = format!(
        "/api/v2/downtimes/calendar?from={}&to={}",
        rfc3339(t),
        rfc3339(t + 20 * DAY)
    );
    let v = o.ok("GET", &cal, None).await?;
    assert_eq!(v["items"].as_array().map(Vec::len), Some(20), "{v}");
    assert_eq!(
        v["items"][19]["targets"][1]["name"],
        "Something outside your sites"
    );
    let r = o
        .send(
            "POST",
            &format!("/api/v2/downtimes/series/{}/end", id(&both)),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = o
        .send("POST", "/api/v2/downtimes/series", Some(daily(theirs, t, t + 60)))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let own = o
        .ok(
            "POST",
            "/api/v2/downtimes/series",
            Some(of(json!([{"kind": "folder", "folder_id": annex}]))),
        )
        .await?;
    assert_eq!((&own["hosts"], &own["can_change"]), (&json!(1), &json!(true)));
    db.drop_db().await?;
    Ok(())
}
