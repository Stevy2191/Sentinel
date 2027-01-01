//! Reports (phase 5, H), against a test database (they skip without one; see
//! `scripts/test-db.sh`) and a stand-in for a mail server.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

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
use sentinel_server::mail::Mailer;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app, reports};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::metrics::{self, Kind as MetricKind, Point, SeriesKey};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

struct Reply {
    status: StatusCode,
    bytes: Vec<u8>,
    name: String,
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
        let name = res.headers().get(header::CONTENT_DISPOSITION);
        let name = name.and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let bytes = res.into_body().collect().await?.to_bytes();
        // Spaces that never break read like others here.
        let text = String::from_utf8_lossy(&bytes).replace('\u{a0}', " ");
        let body = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok(Reply {
            status,
            body,
            bytes: bytes.to_vec(),
            name,
        })
    }

    async fn ok(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.send(method, path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        Ok(r.body)
    }
}

type Mails = Arc<Mutex<Vec<(String, String)>>>;

/// Takes every email: to whom, and all of it.
async fn mail_server(db: &TestDb) -> Result<Mails> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    for (key, value) in [
        ("smtp.host", json!("127.0.0.1")),
        ("smtp.port", json!(port)),
        ("smtp.from", json!("sentinel@example.org")),
        ("smtp.security", json!("none")),
    ] {
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2)")
            .bind(key)
            .bind(value)
            .execute(db.store.pool())
            .await?;
    }
    let mails = Mails::default();
    let kept = mails.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            // A mailer keeps its connection open.
            let kept = kept.clone();
            tokio::spawn(async move { take_mail(stream, &kept).await.is_ok() });
        }
    });
    Ok(mails)
}

async fn take_mail(stream: tokio::net::TcpStream, kept: &Mails) -> Result<()> {
    let mut s = BufReader::new(stream);
    s.write_all(b"220 test\r\n").await?;
    let (mut to, mut line) = (String::new(), String::new());
    loop {
        line.clear();
        if s.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let answer: &[u8] = match line.trim_end() {
            "DATA" => {
                s.write_all(b"354 go\r\n").await?;
                let mut all = String::new();
                loop {
                    line.clear();
                    s.read_line(&mut line).await?;
                    if line == ".\r\n" {
                        break;
                    }
                    all.push_str(&line);
                }
                kept.lock().expect("mails").push((to.clone(), all));
                b"250 ok\r\n"
            }
            "QUIT" => return Ok(s.write_all(b"221 bye\r\n").await?),
            l => {
                if let Some(a) = l.strip_prefix("RCPT TO:") {
                    a.trim_matches(['<', '>']).clone_into(&mut to);
                }
                b"250 ok\r\n"
            }
        };
        s.write_all(answer).await?;
    }
}

/// Two sites with a switch each, the switch at HQ with one behind it, and
/// outages: two at HQ yesterday at noon, one at the Annex.
struct Places {
    hq: i64,
    annex: i64,
    outage: i64,
    elsewhere: i64,
}

async fn places(c: &mut Client) -> Result<Places> {
    let site = |name: &str| json!({"name": name, "parent_id": 1, "site": {}});
    let hq = c.ok("POST", "/api/v2/folders", Some(site("HQ"))).await?["id"]
        .as_i64()
        .expect("an id");
    let annex = c.ok("POST", "/api/v2/folders", Some(site("Annex"))).await?["id"]
        .as_i64()
        .expect("an id");
    let pool = c.state.store.pool().clone();
    let mut hosts = Vec::new();
    for (name, folder) in [("core-sw-01", hq), ("access-sw-01", hq), ("annex-sw-01", annex)] {
        let host =
            json!({"name": name, "address": format!("10.20.1.{}", hosts.len() + 1), "folder_id": folder});
        let made = c.ok("POST", "/api/v2/hosts", Some(host)).await?;
        hosts.push(made["id"].as_i64().expect("an id"));
    }
    let problem = async |host: i64, began: &str, over: &str, root: Option<i64>| -> Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO problems (host_id, service, trigger, severity, output, opened_at, last_change_at, closed_at, root_id)
             SELECT $1, '', '', 'disaster', '', d + $2::INTERVAL, now(), d + $3::INTERVAL, $4
             FROM (SELECT date_trunc('day', now(), 'UTC') - INTERVAL '1 day' AS d) x RETURNING id",
        )
        .bind(host)
        .bind(began)
        .bind(over)
        .bind(root)
        .fetch_one(&pool)
        .await?)
    };
    let outage = problem(hosts[0], "12 hours", "13 hours", None).await?;
    problem(hosts[1], "12 hours", "13 hours", Some(outage)).await?;
    let elsewhere = problem(hosts[2], "14 hours", "14 hours 30 minutes", None).await?;
    for (at, kind, text) in [
        ("12 hours 10 minutes", "comment", "Breaker was off"),
        ("13 hours", "closed", ""),
    ] {
        sqlx::query(
            "INSERT INTO problem_events (problem_id, at, kind, text)
             VALUES ($1, date_trunc('day', now(), 'UTC') - INTERVAL '1 day' + $2::INTERVAL, $3, $4)",
        )
        .bind(outage)
        .bind(at)
        .bind(kind)
        .bind(text)
        .execute(&pool)
        .await?;
    }
    Ok(Places {
        hq,
        annex,
        outage,
        elsewhere,
    })
}

fn part(id: &str, kind: &str) -> Value {
    json!({"id": id, "kind": kind, "title": kind, "on": true})
}

fn setup(name: &str) -> Value {
    json!({
        "name": name, "kind": "period", "title": "", "period": {"last": "day"}, "compare": true,
        "covers": {"folders": [], "groups": [], "tags": [], "severity": "high", "only_down": false,
                   "outside": true, "downtime": false, "minutes": 0},
        "parts": [part("p1", "figures"), part("p2", "summary"), part("p3", "incidents"), part("p4", "by_site"),
                  part("p5", "availability"), part("p6", "by_category"), part("p7", "downtimes"), part("p8", "follow_ups"),
                  part("p9", "trend"), part("p10", "often")],
        "look": {"organization": "Example", "color": "#1f5a73", "paper": "letter", "footer": "", "logo": true},
        "schedule": {"on": false, "every": "day", "weekday": "mon", "day": 1, "time": "07:00", "zone": "UTC"},
        "users": [], "emails": ["boss@example.org"], "formats": ["pdf", "docx"], "review": false
    })
}

async fn tick(c: &Client) -> Result<()> {
    Ok(reports::tick(&c.state.store, &c.state.settings, &Mailer::default()).await?)
}

/// As if the time of a saved report had come.
async fn is_due(c: &Client, id: i64) -> Result<()> {
    sqlx::query("UPDATE report_setups SET next_at = now() - INTERVAL '1 second' WHERE id = $1")
        .bind(id)
        .execute(c.state.store.pool())
        .await?;
    Ok(())
}

fn section<'a>(report: &'a Value, kind: &str) -> &'a Value {
    let all = report["paper"]["sections"].as_array().expect("sections");
    all.iter().find(|s| s["kind"] == kind).expect(kind)
}

#[tokio::test]
async fn an_incident_report_from_draft_to_second_version() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = places(&mut c).await?;
    let id = c
        .ok("POST", "/api/v2/reports", Some(json!({"problems": [p.outage]})))
        .await?["id"]
        .as_i64()
        .expect("an id");
    let one = format!("/api/v2/reports/{id}");
    let r = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&r["status"], &r["title"]),
        (&json!("draft"), &json!("core-sw-01 is down")),
        "{r}"
    );
    let figures = &section(&r, "figures")["blocks"][0]["items"];
    assert_eq!(figures[0]["value"], "1 h");
    // The switch behind it is part of it, not an incident of its own.
    assert_eq!(figures[2]["value"], "1", "{figures}");
    let entries = r["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 3, "{entries:?}");

    // Words, a cause and the order of parts.
    let mut parts = r["parts"].clone();
    parts.as_array_mut().expect("parts").swap(0, 1);
    let to = json!({"title": "Power at HQ", "words": {"p2": "A breaker <tripped>."}, "cause": "power", "parts": parts});
    let r = c.ok("PATCH", &one, Some(to)).await?;
    assert_eq!(
        r["paper"]["sections"][0]["blocks"][0]["text"],
        "A breaker <tripped>."
    );
    assert_eq!(section(&r, "cause")["blocks"][0]["text"], "Power.");
    let said = c
        .ok("GET", &format!("/api/v2/problems/{}/cause", p.outage), None)
        .await?;
    assert_eq!(said["cause"], "power");
    let bad = json!({"parts": [part("p1", "nonsense")]});
    assert_eq!(
        c.send("PATCH", &one, Some(bad)).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let todo = json!({"text": "Replace the breaker", "owner": "J. Rivera", "due": "2030-01-15"});
    let todo = c.ok("POST", &format!("{one}/follow-ups"), Some(todo)).await?["id"].as_i64();
    let todo = format!("/api/v2/reports/follow-ups/{}", todo.expect("an id"));

    // Final: nothing that happens later changes it.
    let r = c.ok("POST", &format!("{one}/final"), None).await?;
    assert_eq!(r["status"], "final");
    assert!(
        section(&r, "follow_ups")
            .to_string()
            .contains("Replace the breaker")
    );
    c.ok("PATCH", &todo, Some(json!({"done": true}))).await?;
    let again = c.ok("GET", &one, None).await?;
    assert_eq!(again["paper"], r["paper"]);
    assert!(again["follow_ups"][0]["done_at"].is_string());
    let late = c.send("PATCH", &one, Some(json!({"title": "x"}))).await?;
    assert_eq!(late.status, StatusCode::CONFLICT);

    for (kind, start) in [("pdf", b"%PDF".as_slice()), ("docx", b"PK")] {
        let f = c.send("GET", &format!("{one}/file?as={kind}"), None).await?;
        assert!(f.bytes.starts_with(start), "{kind}: {}", f.body);
        assert!(f.name.contains("Power at HQ, "), "{}", f.name);
        assert!(f.name.contains(&format!(".{kind}\"")), "{}", f.name);
    }

    // A correction is the next version, and the first one is kept.
    let r = c.ok("POST", &format!("{one}/reopen"), None).await?;
    assert_eq!((&r["status"], &r["version"]), (&json!("draft"), &json!(2)));
    c.ok("PATCH", &one, Some(json!({"title": "Power failure at HQ"})))
        .await?;
    let r = c.ok("POST", &format!("{one}/final"), None).await?;
    assert_eq!(r["versions"][0]["version"], 1);
    let old = c
        .send("GET", &format!("{one}/file?as=pdf&version=1"), None)
        .await?;
    assert!(old.bytes.starts_with(b"%PDF"));
    let none = c
        .send("GET", &format!("{one}/file?as=pdf&version=7"), None)
        .await?;
    assert_eq!(none.status, StatusCode::NOT_FOUND);

    c.ok("POST", &format!("{one}/layout"), None).await?;
    let next = c
        .ok(
            "POST",
            "/api/v2/reports",
            Some(json!({"problems": [p.elsewhere]})),
        )
        .await?;
    let next = c
        .ok("GET", &format!("/api/v2/reports/{}", next["id"]), None)
        .await?;
    assert_eq!(next["parts"][0]["kind"], "summary");

    c.ok("DELETE", &one, None).await?;
    assert_eq!(c.send("GET", &one, None).await?.status, StatusCode::NOT_FOUND);
    let left = c.ok("GET", "/api/v2/reports/follow-ups", None).await?;
    assert_eq!(
        (left.as_array().map(Vec::len), &left[0]["report"]),
        (Some(1), &Value::Null)
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_schedule_makes_a_report_once_and_sends_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    places(&mut c).await?;
    let mails = mail_server(&db).await?;
    let mut s = setup("Daily");
    let paper = c
        .ok("POST", "/api/v2/report-setups/preview", Some(s.clone()))
        .await?;
    assert_eq!(
        paper["sections"][0]["blocks"][0]["items"][0]["value"], "2",
        "{paper}"
    );
    assert_eq!(
        paper["sections"][0]["blocks"][0]["items"][1]["value"],
        "1 h 30 min"
    );

    s["schedule"]["on"] = json!(true);
    let saved = c.ok("POST", "/api/v2/report-setups", Some(s.clone())).await?;
    assert!(saved["next_at"].is_string(), "{saved}");
    assert_eq!(saved["goes_to"], json!(["boss@example.org"]));
    assert_eq!(saved["about"], "Yesterday · all sites · High and Disaster");
    let taken = c.send("POST", "/api/v2/report-setups", Some(s.clone())).await?;
    assert_eq!(taken.status, StatusCode::UNPROCESSABLE_ENTITY);
    tick(&c).await?;
    assert_eq!(mails.lock().expect("mails").len(), 0);

    let id = saved["id"].as_i64().expect("an id");
    is_due(&c, id).await?;
    tick(&c).await?;
    tick(&c).await?;
    {
        let got = mails.lock().expect("mails");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "boss@example.org");
        for has in [
            "Subject: Daily",
            "application/pdf",
            "wordprocessingml",
            "There were 2 incidents",
        ] {
            assert!(got[0].1.contains(has), "{has}");
        }
    }
    let all = c.ok("GET", "/api/v2/reports", None).await?;
    assert_eq!(all.as_array().map(Vec::len), Some(1));
    assert_eq!(
        (&all[0]["status"], &all[0]["made_by"]),
        (&json!("final"), &Value::Null)
    );
    assert!(all[0]["sent_at"].is_string());

    // One that waits for a person: the owner hears of it, and the others get
    // it once it is final.
    sqlx::query("UPDATE users SET email = 'noc@example.org'")
        .execute(c.state.store.pool())
        .await?;
    s["review"] = json!(true);
    c.ok("PUT", &format!("/api/v2/report-setups/{id}"), Some(s.clone()))
        .await?;
    is_due(&c, id).await?;
    tick(&c).await?;
    let to = || -> Vec<String> { mails.lock().expect("mails").iter().map(|m| m.0.clone()).collect() };
    assert_eq!(to(), ["boss@example.org", "noc@example.org"]);
    let draft = c.ok("GET", "/api/v2/reports", None).await?[0].clone();
    assert_eq!(draft["status"], "draft");
    c.ok("POST", &format!("/api/v2/reports/{}/final", draft["id"]), None)
        .await?;
    tick(&c).await?;
    assert_eq!(to()[2..], ["boss@example.org"]);

    // By hand, with a few words.
    let mail =
        json!({"users": [1], "emails": ["Team@example.org"], "note": "As promised", "formats": ["pdf"]});
    let send = format!("/api/v2/reports/{}/email", draft["id"]);
    c.ok("POST", &send, Some(mail)).await?;
    assert_eq!(mails.lock().expect("mails").len(), 5);
    assert!(mails.lock().expect("mails")[4].1.contains("As promised"));
    let bad = json!({"emails": ["Boss <boss@example.org>"], "formats": ["pdf"]});
    assert_eq!(
        c.send("POST", &send, Some(bad)).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    c.ok("DELETE", &format!("/api/v2/report-setups/{id}"), None)
        .await?;
    assert_eq!(
        c.ok("GET", "/api/v2/reports", None)
            .await?
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn an_email_that_fails_is_tried_again() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    places(&mut c).await?;
    let saved = c
        .ok("POST", "/api/v2/report-setups", Some(setup("Daily")))
        .await?;
    let id = saved["id"].as_i64().expect("an id");
    is_due(&c, id).await?;
    tick(&c).await?;
    let now = c.ok("GET", &format!("/api/v2/report-setups/{id}"), None).await?;
    assert!(now["problem"].is_string(), "{now}");
    let mails = mail_server(&db).await?;
    tick(&c).await?;
    assert_eq!(mails.lock().expect("mails").len(), 0);
    sqlx::query("UPDATE report_mails SET due_at = now()")
        .execute(c.state.store.pool())
        .await?;
    tick(&c).await?;
    assert_eq!(mails.lock().expect("mails").len(), 1);
    let now = c.ok("GET", &format!("/api/v2/report-setups/{id}"), None).await?;
    assert_eq!(now["problem"], Value::Null);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn people_see_reports_about_their_sites_only() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = places(&mut c).await?;
    let pool = c.state.store.pool().clone();
    let made = async |c: &mut Client, ids: &[i64]| -> Result<i64> {
        let r = c
            .ok("POST", "/api/v2/reports", Some(json!({"problems": ids})))
            .await?;
        Ok(r["id"].as_i64().expect("an id"))
    };
    let (hq, both) = (
        made(&mut c, &[p.outage]).await?,
        made(&mut c, &[p.outage, p.elsewhere]).await?,
    );
    let everywhere = c.ok("POST", "/api/v2/report-setups", Some(setup("All"))).await?;
    let mut own = setup("HQ only");
    own["covers"]["folders"] = json!([p.hq]);
    c.ok("POST", "/api/v2/report-setups", Some(own)).await?;

    // Now the same person makes reports about HQ only.
    sqlx::query(
        "WITH r AS (INSERT INTO roles (name) VALUES ('Reporter') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere) SELECT id, '{reports.manage}', true FROM r)
         UPDATE user_roles SET role_id = r.id FROM r",
    )
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) VALUES (1, $1)")
        .bind(p.hq)
        .execute(&pool)
        .await?;
    let list = c.ok("GET", "/api/v2/reports", None).await?;
    let ids: Vec<i64> = list
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|r| r["id"].as_i64())
        .collect();
    assert_eq!(ids, [hq]);
    for path in [
        format!("/api/v2/reports/{both}"),
        format!("/api/v2/reports/{both}/file?as=pdf"),
    ] {
        assert_eq!(
            c.send("GET", &path, None).await?.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let list = c.ok("GET", "/api/v2/report-setups", None).await?;
    assert_eq!(
        (list.as_array().map(Vec::len), &list[0]["name"]),
        (Some(1), &json!("HQ only"))
    );
    let path = format!("/api/v2/report-setups/{}", everywhere["id"]);
    assert_eq!(c.send("DELETE", &path, None).await?.status, StatusCode::NOT_FOUND);
    let other = c
        .send(
            "POST",
            "/api/v2/reports",
            Some(json!({"problems": [p.elsewhere]})),
        )
        .await?;
    assert_eq!(other.status, StatusCode::UNPROCESSABLE_ENTITY);

    // "Everywhere" is their site, and nothing of another one is in a preview.
    let paper = c
        .ok("POST", "/api/v2/report-setups/preview", Some(setup("x")))
        .await?;
    assert!(
        paper["subtitle"].as_str().is_some_and(|s| s.contains(" · HQ · ")),
        "{paper}"
    );
    assert!(!paper.to_string().contains("annex-sw-01"));
    let mut outside = setup("y");
    outside["covers"]["folders"] = json!([p.annex]);
    let r = c
        .send("POST", "/api/v2/report-setups/preview", Some(outside))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Without "Make reports" people only read.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(&pool)
        .await?;
    let r = c.ok("GET", &format!("/api/v2/reports/{hq}"), None).await?;
    assert_eq!(r["can_change"], false);
    for (method, path) in [
        ("POST", format!("/api/v2/reports/{hq}/final")),
        ("DELETE", format!("/api/v2/reports/{hq}")),
        ("POST", format!("/api/v2/reports/{hq}/reopen")),
    ] {
        assert_eq!(
            c.send(method, &path, None).await?.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_logo_must_be_a_picture() -> Result<()> {
    use base64::Engine as _;
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let b64 = |b: &[u8]| json!({"data": base64::engine::general_purpose::STANDARD.encode(b)});
    for bad in [b"<svg/>".as_slice(), b"\x89PNG\r\n\x1a\nbroken"] {
        let r = c.send("PUT", "/api/v2/reports/logo", Some(b64(bad))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let png = include_bytes!("../../../web/public/apple-touch-icon.png");
    c.ok("PUT", "/api/v2/reports/logo", Some(b64(png))).await?;
    assert!(c.ok("GET", "/api/v2/reports/logo/version", None).await?["version"].is_string());
    assert_eq!(c.send("GET", "/api/v2/reports/logo", None).await?.bytes, png);
    c.ok("DELETE", "/api/v2/reports/logo", None).await?;
    assert_eq!(
        c.send("GET", "/api/v2/reports/logo", None).await?.status,
        StatusCode::NOT_FOUND
    );
    Ok(db.drop_db().await?)
}

/// A printer at HQ whose toner went from 35 % to 4 % in 40 days, and a
/// problem about it for the last six.
async fn low_toner(c: &mut Client, folder: i64) -> Result<i64> {
    let host = json!({"name": "printer-01", "address": "10.20.1.40", "folder_id": folder});
    let host = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"]
        .as_i64()
        .expect("an id");
    let pool = c.state.store.pool().clone();
    sqlx::query(
        "INSERT INTO services (host_id, name, kind, params)
         VALUES ($1, 'Black toner', 'snmp', '{\"metric\": \"supply_pct\", \"instance\": \"Black toner\"}')",
    )
    .bind(host)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO state_changes (host_id, service, at, old_state, state, state_type, output)
         VALUES ($1, '', now() - INTERVAL '50 days', NULL, 'UP', 'hard', '')",
    )
    .bind(host)
    .execute(&pool)
    .await?;
    let mut conn = pool.acquire().await?;
    let now = jiff::Timestamp::now().as_second();
    // The way it answers pings has nothing to do with its toner.
    for (service, metric, instance, unit, last) in [
        ("", "rtt_avg", "", "ms", 2.0),
        ("@device", "supply_pct", "Black toner", "%", 4.0),
    ] {
        let key = SeriesKey {
            host_id: host,
            service,
            metric,
            instance,
            kind: MetricKind::Gauge,
            unit,
        };
        let id = metrics::series(&mut conn, &key).await?;
        let points: Vec<Point> = (0..40 * 24)
            .map(|h| Point {
                series_id: id,
                at: now - h * 3_600,
                value: Some(if unit == "%" {
                    last + (h as f64 / 31.0).floor()
                } else {
                    last
                }),
                text: None,
            })
            .collect();
        metrics::insert(&mut conn, &points).await?;
    }
    for view in ["metrics_5m", "metrics_1h"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CALL refresh_continuous_aggregate('{view}', NULL, NULL)"
        )))
        .execute(&mut *conn)
        .await?;
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO problems (host_id, service, trigger, severity, output, opened_at, last_change_at)
         VALUES ($1, 'Black toner', '', 'average', 'Black toner: 8 %, WARN at 10 % or less.',
                 now() - INTERVAL '6 days', now() - INTERVAL '6 days') RETURNING id",
    )
    .bind(host)
    .fetch_one(&pool)
    .await?;
    sqlx::query(
        "UPDATE problems SET severity = 'information', output = 'Black toner: 4 %, WARN at 10 % or less.',
                last_change_at = now() - INTERVAL '1 day' WHERE id = $1",
    )
    .bind(id)
    .execute(&pool)
    .await?;
    Ok(id)
}

#[tokio::test]
async fn a_report_fits_its_incident_and_every_row_can_be_changed() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = places(&mut c).await?;
    let problem = low_toner(&mut c, p.hq).await?;
    let id = c
        .ok("POST", "/api/v2/reports", Some(json!({"problems": [problem]})))
        .await?["id"]
        .clone();
    let one = format!("/api/v2/reports/{id}");
    let r = c.ok("GET", &one, None).await?;
    assert_eq!(r["title"], "printer-01: Black toner is low");
    let text = |r: &Value, kind: &str| {
        section(r, kind)["blocks"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let summary = text(&r, "summary");
    assert!(
        summary.starts_with("Black toner on printer-01 at HQ fell below its limit of 10 % on "),
        "{summary}"
    );
    assert!(
        summary.contains("It is at 4 % now. The device stayed online."),
        "{summary}"
    );
    let cause = text(&r, "cause");
    assert!(
        cause.contains("little by little") && cause.contains("Normal use"),
        "{cause}"
    );
    // Its own level with its limit, and not the ping.
    let chart = &section(&r, "chart")["blocks"][0];
    assert!(
        chart["label"]
            .as_str()
            .is_some_and(|l| l.starts_with("Black toner, printer-01, in %.")),
        "{}",
        chart["label"]
    );
    assert_eq!(chart["limits"], json!([{"at": 10.0, "text": "10 %"}]));
    let timeline = &section(&r, "timeline")["blocks"][0]["rows"];
    assert_eq!(
        timeline[1][1]["text"],
        "Severity changed from Average to Information, at 4 %"
    );

    // Other words in a row, one row less, one of our own.
    let key = |r: &Value, part: &str, n: usize| r["rows"][part][n]["key"].as_str().expect("a key").to_owned();
    let (first, severity) = (key(&r, "p6", 0), key(&r, "p1", 3));
    let mut parts = r["parts"].clone();
    parts[0]["without"] = json!([severity]);
    parts[3]["added"] = json!([["HQ", "Payroll", "1 h"]]);
    let words = json!({format!("p6/{first}/1"): "The toner ran low", "p5/label/0": "How full it was", "/subtitle": "For the board"});
    let r = c
        .ok("PATCH", &one, Some(json!({"words": words, "parts": parts})))
        .await?;
    assert_eq!(
        section(&r, "timeline")["blocks"][0]["rows"][0][1]["text"],
        "The toner ran low"
    );
    assert_eq!(section(&r, "chart")["blocks"][0]["label"], "How full it was");
    assert_eq!(r["paper"]["subtitle"], "For the board");
    assert_eq!(
        section(&r, "affected")["blocks"][0]["rows"][1][1]["text"],
        "Payroll"
    );
    assert_eq!(
        section(&r, "figures")["blocks"][0]["items"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
    assert_eq!(r["rows"]["p1"][3]["out"], true);
    // And back to what Sentinel says.
    let r = c
        .ok(
            "PATCH",
            &one,
            Some(json!({"words": {format!("p6/{first}/1"): null}})),
        )
        .await?;
    assert!(
        section(&r, "timeline")["blocks"][0]["rows"][0][1]["text"]
            .as_str()
            .is_some_and(|t| t.contains("fell below its limit"))
    );
    let bad = json!({"words": {"p99/x/0": "x"}});
    assert_eq!(
        c.send("PATCH", &one, Some(bad)).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Final keeps the changes, without the part that has nothing to say.
    let r = c.ok("POST", &format!("{one}/final"), None).await?;
    let kinds: Vec<&Value> = r["paper"]["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|s| &s["kind"])
        .collect();
    assert!(!kinds.contains(&&json!("follow_ups")), "{kinds:?}");
    assert_eq!(section(&r, "chart")["blocks"][0]["label"], "How full it was");
    let f = c.send("GET", &format!("{one}/file?as=pdf"), None).await?;
    assert!(f.bytes.starts_with(b"%PDF"));
    Ok(())
}
