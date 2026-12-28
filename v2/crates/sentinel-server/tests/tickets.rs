//! Tickets at Zoho Desk (phase 2, D13), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and a stand-in for Zoho.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{CheckResult, Judge, Verdict};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::tickets::{ConnectInput, TestInput, Tickets};
use sentinel_server::{AppState, app};
use sentinel_server::{alerts, health, mail::Mailer};
use sentinel_state::HostState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use sentinel_tickets::zoho::Servers;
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

async fn judge(db: &TestDb, host_id: i64, at: i64, state: HostState) -> Result<()> {
    let r = CheckResult {
        host_id,
        service: String::new(),
        at,
        verdict: Verdict::Host(state),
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

/// A ticket at the stand-in.
#[derive(Debug, Clone, Default)]
struct Ticket {
    fields: serde_json::Map<String, Value>,
    /// Author and text.
    comments: Vec<(String, String)>,
}

impl Ticket {
    fn text(&self, field: &str) -> &str {
        self.fields.get(field).and_then(Value::as_str).unwrap_or_default()
    }

    fn json(&self, n: usize) -> Value {
        let mut v = Value::Object(self.fields.clone());
        v["id"] = json!((n + 1).to_string());
        v["ticketNumber"] = json!((101 + n).to_string());
        v["statusType"] = v["status"].clone();
        v["webUrl"] = json!(format!("https://desk.example.org/{}", 101 + n));
        v["commentCount"] = json!(self.comments.len().to_string());
        v
    }
}

#[derive(Default)]
struct Desk {
    tickets: Vec<Ticket>,
    /// The next one is opened, but the answer gets lost.
    lose_answer: bool,
    /// Refuses tickets for a person.
    nobody: bool,
    /// Refuses tickets with this in a custom field.
    no_value: Option<&'static str>,
    /// The sign-in is taken back.
    signed_out: bool,
    /// Refuses everything with this status.
    down: Option<u16>,
}

/// Plays Zoho's sign-in and Desk servers.
#[derive(Clone, Default)]
struct Zoho(Arc<Mutex<Desk>>);

impl Zoho {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().expect("no panic")
    }

    fn ticket(&self, n: usize) -> Ticket {
        self.desk().tickets.get(n).cloned().unwrap_or_default()
    }

    fn answer(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let mut d = self.desk();
        if path == "/oauth/v2/token" {
            return match (d.signed_out, body.contains("grant_type=authorization_code")) {
                (true, _) => (400, json!({"error": "invalid_code"})),
                (_, true) => (
                    200,
                    json!({"refresh_token": "r3fresh", "access_token": "a", "expires_in": 3600}),
                ),
                _ => (200, json!({"access_token": "a", "expires_in": 3600})),
            };
        }
        if let Some(status) = d.down {
            return (status, json!({}));
        }
        let given: Value = serde_json::from_str(body).unwrap_or_default();
        let parts: Vec<&str> = path.trim_start_matches("/api/v1/").split('/').collect();
        let at = |id: &str| id.parse::<usize>().map_or(usize::MAX, |n| n.wrapping_sub(1));
        match (method, parts.as_slice()) {
            ("GET", ["organizations"]) => (200, json!({"data": [{"id": "700", "companyName": "Example"}]})),
            ("GET", ["departments"]) => (200, json!({"data": [{"id": "11", "name": "IT"}]})),
            ("GET", ["agents"]) => (
                200,
                json!({"data": [{"id": "55", "firstName": "Alex", "lastName": "Kim"}]}),
            ),
            ("POST", ["tickets"]) => {
                if d.nobody && given.get("assigneeId").is_some() {
                    let e = json!({"errorCode": "INVALID_DATA", "errors": [{"fieldName": "/assigneeId"}]});
                    return (422, e);
                }
                let cf = given["cf"].as_object().cloned().unwrap_or_default();
                if let Some((id, _)) = cf.iter().find(|(_, v)| v.as_str() == d.no_value) {
                    let e = json!({"errorCode": "INVALID_DATA",
                                   "errors": [{"fieldName": format!("/cf/{id}")}]});
                    return (422, e);
                }
                d.tickets.push(Ticket {
                    fields: given.as_object().cloned().unwrap_or_default(),
                    comments: Vec::new(),
                });
                if std::mem::take(&mut d.lose_answer) {
                    return (500, json!({}));
                }
                (200, d.tickets[d.tickets.len() - 1].json(d.tickets.len() - 1))
            }
            ("GET", ["tickets", "search"]) => {
                let all: Vec<Value> = d.tickets.iter().enumerate().map(|(n, t)| t.json(n)).collect();
                (200, json!({"data": all}))
            }
            (_, ["tickets", id, rest @ ..]) => {
                let n = at(id);
                let Some(t) = d.tickets.get_mut(n) else {
                    return (404, json!({"errorCode": "URL_NOT_FOUND"}));
                };
                match (method, rest) {
                    ("PATCH", []) => t.fields.extend(given.as_object().cloned().unwrap_or_default()),
                    ("POST", ["comments"]) => {
                        let text = given["content"]
                            .as_str()
                            .unwrap_or_default()
                            .replace("<br>", "\n");
                        t.comments.push(("Sean's own account".to_owned(), text));
                    }
                    ("GET", ["comments"]) => {
                        let all: Vec<Value> = t
                            .comments
                            .iter()
                            .enumerate()
                            .rev()
                            .map(|(i, (by, text))| {
                                json!({"id": (n * 1000 + i + 1).to_string(), "content": text,
                                "contentType": "plainText", "commenter": {"name": by}})
                            })
                            .collect();
                        return (200, json!({"data": all}));
                    }
                    _ => {}
                }
                (200, t.json(n))
            }
            _ => (404, json!({})),
        }
    }

    async fn start() -> Result<(Self, Servers)> {
        let zoho = Self::default();
        let keep = zoho.clone();
        let router = axum::Router::new().fallback(move |req: Request<Body>| {
            let zoho = keep.clone();
            async move {
                let (parts, body) = req.into_parts();
                let bytes = body.collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let (status, answer) = zoho.answer(parts.method.as_str(), parts.uri.path(), &text);
                (
                    StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
                    axum::Json(answer),
                )
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { axum::serve(listener, router).await });
        let servers = Servers {
            accounts: base.clone(),
            desk: base,
        };
        Ok((zoho, servers))
    }
}

/// Everything a test needs: Sentinel, connected to the stand-in, with a host
/// and an action that opens a ticket at once.
struct Setup {
    db: TestDb,
    c: Client,
    zoho: Zoho,
    tickets: Tickets,
    host: i64,
}

const DESK: &str = "/api/v2/ticketing";

impl Setup {
    async fn new() -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let mut c = Client::new(&db).await?;
        let (zoho, servers) = Zoho::start().await?;
        let tickets = Tickets::new(
            c.state.store.clone(),
            c.state.settings.clone(),
            Outbound::new(ExactNames)?,
        )
        .at(servers);
        let input = ConnectInput {
            data_center: "us".to_owned(),
            client_id: "1000.ABC".to_owned(),
            client_secret: "s3cret".to_owned(),
            code: "1000.code".to_owned(),
        };
        let (actor, origin) = (Actor::system("test"), Origin::default());
        let view = tickets
            .connect(&input, &actor, &origin)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        assert_eq!(
            view.settings.organization.map(|o| o.name).as_deref(),
            Some("Example"),
            "the only one is chosen"
        );
        assert_eq!(
            view.not_ready.as_deref(),
            Some("Enter the contact's email address.")
        );
        let set = json!({
            "enabled": true, "contact_email": "sentinel@example.org",
            "routes": [{"when": {"kind": "service", "names": ["Backup*"]},
                        "to": {"department": {"id": "12", "name": "Servers"}}}],
            "fields": [{"id": "cf_type", "name": "Type", "value": "Incident"}],
            "otherwise": {"department": {"id": "11", "name": "IT"}, "assignee": {"id": "55", "name": "Alex Kim"},
                          // From before there were fields.
                          "category": "Network"},
        });
        let v = c.ok("PUT", DESK, Some(set)).await?;
        assert_eq!(
            (&v["not_ready"], &v["wait_from"]),
            (&Value::Null, &json!("high")),
            "{v}"
        );
        // Nobody is told by message here.
        sqlx::query("UPDATE alert_actions SET enabled = false")
            .execute(db.store.pool())
            .await?;
        let action = json!({"name": "Tickets", "steps": [{"kind": "ticket"}]});
        c.ok("POST", "/api/v2/alert-actions", Some(action)).await?;
        let body =
            json!({"folder_id": 1, "name": "core-sw-01", "check_mode": "icmp", "address": "10.20.1.5"});
        let host = id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?);
        let s = Self {
            db,
            c,
            zoho,
            tickets,
            host,
        };
        s.is(600, HostState::Up).await?;
        Ok(Some(s))
    }

    /// What the check said so many seconds ago.
    async fn is(&self, ago: i64, state: HostState) -> Result<()> {
        judge(&self.db, self.host, health::now() - ago, state).await
    }

    /// The engine and the desk's turn.
    async fn turn(&self) -> Result<()> {
        let c = &self.c.state;
        alerts::tick(&c.store, &c.settings, &Mailer::default(), health::now()).await?;
        self.tickets.work(false, health::now()).await?;
        Ok(())
    }

    /// A look at what people did at the desk.
    async fn look(&self) -> Result<()> {
        sqlx::query("UPDATE tickets SET checked_at = now() - interval '1 hour'")
            .execute(self.db.store.pool())
            .await?;
        self.tickets.work(true, health::now()).await?;
        Ok(())
    }

    /// As if time went by.
    async fn later(&self) -> Result<()> {
        for sql in [
            "UPDATE ticket_jobs SET due_at = now()",
            "UPDATE ticket_desks SET paused_until = NULL",
        ] {
            sqlx::query(sql).execute(self.db.store.pool()).await?;
        }
        Ok(())
    }

    /// The newest problem.
    async fn problem(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT max(id) FROM problems")
            .fetch_one(self.db.store.pool())
            .await?)
    }

    async fn act(&mut self, action: Value) -> Result<Value> {
        let mut body = action;
        body["ids"] = json!([self.problem().await?]);
        self.c.ok("POST", "/api/v2/problems/actions", Some(body)).await
    }

    async fn severity(&self, severity: &str) -> Result<()> {
        sqlx::query("UPDATE problems SET severity = $1 WHERE closed_at IS NULL")
            .bind(severity)
            .execute(self.db.store.pool())
            .await?;
        Ok(())
    }

    async fn ticket(&mut self) -> Result<Value> {
        let path = format!("/api/v2/problems/{}/ticket", self.problem().await?);
        Ok(self.c.ok("GET", &path, None).await?["ticket"].take())
    }

    async fn timeline(&mut self) -> Result<Vec<Value>> {
        let path = format!("/api/v2/problems/{}/events", self.problem().await?);
        let v = self.c.ok("GET", &path, None).await?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }
}

#[tokio::test]
async fn a_serious_ticket_waits_for_the_fix() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let own = json!({"changes": {"general.external_url": "https://monitor.example.org"}});
    s.c.ok("PUT", "/api/v2/settings", Some(own)).await?;
    s.is(300, HostState::Down).await?;
    s.severity("high").await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert!(t.text("subject").starts_with("core-sw-01 is down"), "{t:?}");
    assert!(t.text("description").contains("No answer"), "{t:?}");
    for (field, want) in [
        ("departmentId", "11"),
        ("assigneeId", "55"),
        ("category", "Network"),
        ("priority", "High"),
        ("status", "Open"),
    ] {
        assert_eq!(t.text(field), want, "{field}");
    }
    assert_eq!(t.fields["cf"], json!({"cf_type": "Incident"}));
    let path = format!("/api/v2/problems/{}", s.problem().await?);
    let p = s.c.ok("GET", &path, None).await?;
    let ticket = json!({"number": "101", "url": "https://desk.example.org/101"});
    assert_eq!(p["ticket"], ticket);

    // One problem, one ticket; what happens goes on it.
    s.act(json!({"action": "acknowledge", "note": "On my way"}))
        .await?;
    let again = s.act(json!({"action": "open_ticket"})).await?;
    assert_eq!(again["skipped"][0]["reason"], "It has a ticket already.");
    s.severity("disaster").await?;
    s.turn().await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!(s.zoho.desk().tickets.len(), 1);
    assert_eq!(t.comments[0].1, "Sentinel: noc is on it:\n\nOn my way");
    assert!(
        t.comments[1]
            .1
            .starts_with("Sentinel: It got worse: Disaster now, was High"),
        "{t:?}"
    );

    // It is over, but nobody said why.
    s.is(60, HostState::Up).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!((t.text("status"), t.text("resolution")), ("Open", ""));
    assert!(
        t.comments[2].1.contains("with \"This fixed it\" checked")
            && t.comments[2].1.ends_with(
                "https://monitor.example.org/problems/1\">https://monitor.example.org/problems/1</a>"
            ),
        "{t:?}"
    );
    assert_eq!(s.ticket().await?["waits_for_fix"], true);
    s.act(json!({"action": "comment", "note": "Looks fine now"}))
        .await?;
    s.turn().await?;
    assert_eq!(
        s.zoho.ticket(0).text("status"),
        "Open",
        "a comment alone is no fix"
    );

    s.act(json!({"action": "comment", "note": "New <power> supply", "fixed": true}))
        .await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!(t.text("status"), "Closed");
    let report = t.text("resolution");
    for part in [
        "Report from Sentinel",
        "after 4 minutes.\n",
        "\n\nWhat fixed it: New <power> supply (noc,",
        "noc is on it: On my way",
        "Looks fine now",
    ] {
        assert!(report.contains(part), "{part}: {report}");
    }
    assert!(!report.contains("<br>"), "Zoho shows tags there: {report}");
    let v = s.ticket().await?;
    assert_eq!(
        (&v["state"], &v["waits_for_fix"]),
        (&json!("closed"), &json!(false)),
        "{v}"
    );
    Ok(s.db.drop_db().await?)
}

/// How the list shows the newest problem: whether it is there, and whether
/// it needs a fix note.
async fn listed(s: &mut Setup, state: &str) -> Result<Option<bool>> {
    let newest = s.problem().await?;
    let path = format!("/api/v2/problems?state={state}");
    let v = s.c.ok("GET", &path, None).await?;
    let items = v["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(v["total"], items.len(), "{v}");
    let p = items.into_iter().find(|p| id(p) == newest);
    Ok(p.map(|p| p["needs_fix"] == true))
}

#[tokio::test]
async fn it_stays_in_the_list_until_someone_says_what_fixed_it() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.is(300, HostState::Down).await?;
    s.severity("high").await?;
    s.turn().await?;
    assert_eq!(listed(&mut s, "unfinished").await?, Some(false), "still open");
    s.is(60, HostState::Up).await?;
    assert_eq!(
        listed(&mut s, "unfinished").await?,
        None,
        "the desk has not heard yet"
    );
    s.turn().await?;
    assert_eq!(listed(&mut s, "unfinished").await?, Some(true));
    assert_eq!(listed(&mut s, "closed").await?, Some(true));
    assert_eq!(listed(&mut s, "open").await?, None, "it does not count as open");
    let last = s.timeline().await?.last().cloned().unwrap_or_default();
    assert_eq!(last["detail"]["waits"], true, "{last}");

    // The note is enough, even while Zoho cannot be reached.
    s.zoho.desk().down = Some(503);
    s.act(json!({"action": "comment", "note": "New cable", "fixed": true}))
        .await?;
    assert_eq!(listed(&mut s, "unfinished").await?, None);
    for _ in 0..4 {
        s.later().await?;
        s.turn().await?;
    }
    let events = s.timeline().await?;
    let late: Vec<&Value> = events.iter().filter(|e| e["detail"]["again"] == true).collect();
    assert_eq!(late.len(), 1, "said once: {events:?}");
    s.zoho.desk().down = None;
    s.later().await?;
    s.turn().await?;
    assert_eq!(s.zoho.ticket(0).text("status"), "Closed");
    let last = s.timeline().await?.last().cloned().unwrap_or_default();
    assert_eq!(last["detail"]["report"], true, "{last}");
    assert_eq!(listed(&mut s, "closed").await?, Some(false));
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn entering_its_own_number_does_not_cut_a_ticket_off() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.is(300, HostState::Down).await?;
    s.severity("high").await?;
    s.turn().await?;
    s.act(json!({"action": "ticket", "ticket": "#101", "note": "Turned the power back on"}))
        .await?;
    s.turn().await?;
    let said = |s: &Setup| {
        s.zoho
            .ticket(0)
            .comments
            .last()
            .map(|c| c.1.clone())
            .unwrap_or_default()
    };
    assert_eq!(said(&s), "Sentinel: noc wrote:\n\nTurned the power back on");
    let v = s.act(json!({"action": "ticket", "ticket": "101"})).await?;
    assert_eq!(v["changed"], json!([]), "nothing to do: {v}");

    // Another number is a person's; Sentinel's own is left alone.
    s.act(json!({"action": "ticket", "ticket": "110"})).await?;
    s.is(60, HostState::Up).await?;
    s.act(json!({"action": "comment", "note": "New cable", "fixed": true}))
        .await?;
    s.turn().await?;
    assert_eq!(s.zoho.ticket(0).comments.len(), 1);
    assert_eq!(s.zoho.ticket(0).text("status"), "Open");

    // The right one again: the desk hears what it missed, once.
    s.act(json!({"action": "ticket", "ticket": "101"})).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!((t.text("status"), t.comments.len()), ("Closed", 2), "{t:?}");
    assert!(t.text("resolution").contains("New cable"), "{t:?}");

    // A problem that had another ticket does not get this one.
    s.is(50, HostState::Down).await?;
    s.act(json!({"action": "ticket", "ticket": "101"})).await?;
    assert_eq!(s.ticket().await?, Value::Null);
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn the_update_repairs_tickets_that_were_cut_off() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.is(300, HostState::Down).await?;
    s.severity("high").await?;
    s.turn().await?;
    s.is(60, HostState::Up).await?;
    s.turn().await?;
    // What the version before did when someone entered the same number.
    for sql in [
        "DELETE FROM ticket_problems",
        "INSERT INTO problem_events (problem_id, kind, actor, text, detail)
         SELECT max(id), 'ticket', 'noc', 'Power', '{\"ticket\": \"101\", \"url\": null}' FROM problems",
    ] {
        sqlx::query(sql).execute(s.db.store.pool()).await?;
    }
    s.act(json!({"action": "comment", "note": "New cable", "fixed": true}))
        .await?;
    s.turn().await?;
    assert_eq!(s.zoho.ticket(0).text("status"), "Open");

    let migration = include_str!("../../../migrations/0063_relink_tickets.sql");
    let repair = migration
        .find("DO $$")
        .map(|at| &migration[at..])
        .unwrap_or_default();
    sqlx::raw_sql(repair).execute(s.db.store.pool()).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!((t.text("status"), t.comments.len()), ("Closed", 2), "{t:?}");
    assert!(t.text("resolution").contains("New cable"), "{t:?}");
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn a_minor_one_closes_and_opens_again() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.is(500, HostState::Down).await?;
    s.severity("warning").await?;
    sqlx::query("UPDATE problem_events SET detail = '{\"severity\": \"warning\"}' WHERE kind = 'opened'")
        .execute(s.db.store.pool())
        .await?;
    sqlx::query("DELETE FROM problem_events WHERE kind = 'severity'")
        .execute(s.db.store.pool())
        .await?;
    s.turn().await?;
    s.is(400, HostState::Up).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!(t.text("status"), "Closed");
    assert!(
        t.text("resolution")
            .contains("Nobody wrote down a fix. It may have recovered on its own."),
        "{t:?}"
    );
    assert_eq!(t.text("priority"), "Medium");

    // The same thing a little later: the same ticket.
    s.is(300, HostState::Down).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!((s.zoho.desk().tickets.len(), t.text("status")), (1, "Open"));
    assert!(
        t.comments
            .last()
            .is_some_and(|c| c.1.contains("it happened again")),
        "{t:?}"
    );
    s.act(json!({"action": "comment", "note": "Tightened the cable", "fixed": true}))
        .await?;
    s.is(200, HostState::Up).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!(t.text("status"), "Closed");
    assert!(t.text("resolution").contains("It happened 2 times."), "{t:?}");
    assert!(t.text("resolution").contains("Tightened the cable"), "{t:?}");

    // Over before the desk heard of it: no ticket.
    sqlx::query("UPDATE tickets SET closed_at = now() - interval '2 days'")
        .execute(s.db.store.pool())
        .await?;
    s.is(100, HostState::Down).await?;
    s.zoho.desk().down = Some(503);
    s.turn().await?;
    let view = s.c.ok("GET", DESK, None).await?;
    assert!(
        view["paused_until"].is_string() && view["last_error"].is_string(),
        "{view}"
    );
    s.zoho.desk().down = None;
    s.is(50, HostState::Up).await?;
    s.later().await?;
    s.turn().await?;
    assert_eq!(s.zoho.desk().tickets.len(), 1);
    assert_eq!(s.ticket().await?["state"], "canceled");
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn what_people_do_at_the_desk_comes_back() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.is(300, HostState::Down).await?;
    s.severity("high").await?;
    s.turn().await?;
    s.act(json!({"action": "comment", "note": "Checking"})).await?;
    s.turn().await?;
    {
        let mut d = s.zoho.desk();
        let t = &mut d.tickets[0];
        t.comments.push(("Alex Kim".to_owned(), "At the rack".to_owned()));
        t.fields.insert(
            "assignee".to_owned(),
            json!({"firstName": "Alex", "lastName": "Kim"}),
        );
    }
    s.look().await?;
    s.look().await?;
    let events = s.timeline().await?;
    let said: Vec<&Value> = events.iter().filter(|e| e["kind"] == "comment").collect();
    assert_eq!(said.len(), 2, "each once, and not Sentinel's own: {said:?}");
    assert_eq!(
        (&said[1]["by"], &said[1]["text"]),
        (&json!("Alex Kim (Zoho Desk)"), &json!("At the rack"))
    );
    assert_eq!(s.ticket().await?["assignee"], "Alex Kim");
    s.turn().await?;
    assert_eq!(s.zoho.ticket(0).comments.len(), 2, "it does not go back there");

    // Closed there with a resolution, which stays.
    s.is(60, HostState::Up).await?;
    s.turn().await?;
    {
        let mut d = s.zoho.desk();
        let f = &mut d.tickets[0].fields;
        f.insert("status".to_owned(), json!("Closed"));
        f.insert(
            "resolution".to_owned(),
            json!("Replaced the switch\n\nand <2 m of cable"),
        );
    }
    s.look().await?;
    assert_eq!(
        s.zoho.ticket(0).text("resolution"),
        "Replaced the switch\n\nand <2 m of cable"
    );
    let events = s.timeline().await?;
    let last = events.last().cloned().unwrap_or_default();
    assert_eq!(
        (&last["text"], &last["detail"]["fixed"]),
        (&json!("Replaced the switch\n\nand <2 m of cable"), &json!(true)),
        "{last}"
    );
    assert_eq!(s.ticket().await?["waits_for_fix"], false);

    // A person's own ticket is left alone.
    s.act(json!({"action": "ticket", "ticket": "CHG-7"})).await?;
    assert_eq!(s.ticket().await?, Value::Null);
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn trouble_at_the_desk_makes_no_second_ticket() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    // Opened, but the answer was lost.
    s.zoho.desk().lose_answer = true;
    s.is(300, HostState::Down).await?;
    s.turn().await?;
    assert_eq!(s.ticket().await?["state"], "new");
    s.later().await?;
    s.turn().await?;
    assert_eq!(s.zoho.desk().tickets.len(), 1, "it was found");
    assert_eq!(s.ticket().await?["number"], "101");

    // It was deleted there.
    s.zoho.desk().tickets.clear();
    s.act(json!({"action": "comment", "note": "Hello?"})).await?;
    s.turn().await?;
    assert_eq!(s.ticket().await?["state"], "gone");
    let last = s.timeline().await?.last().cloned().unwrap_or_default();
    assert_eq!(last["detail"]["failed"], true, "{last}");
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn a_person_who_left_or_a_lost_sign_in_stop_nothing_for_good() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.zoho.desk().nobody = true;
    s.is(300, HostState::Down).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert!(
        t.text("subject").starts_with("core-sw-01") && !t.fields.contains_key("assigneeId"),
        "{t:?}"
    );
    let events = s.timeline().await?;
    let note = events
        .iter()
        .find(|e| e["kind"] == "ticket")
        .cloned()
        .unwrap_or_default();
    assert!(
        note["text"]
            .as_str()
            .is_some_and(|x| x.contains("did not take the person")),
        "{note}"
    );

    // A new connection, so that the token in memory is not used.
    s.zoho.desk().signed_out = true;
    sqlx::query("UPDATE ticket_desks SET settings = settings || '{\"open_status\": \"New\"}'")
        .execute(s.db.store.pool())
        .await?;
    s.act(json!({"action": "comment", "note": "Checking"})).await?;
    s.turn().await?;
    let v = s.c.ok("GET", DESK, None).await?;
    assert!(
        v["last_error"]
            .as_str()
            .is_some_and(|x| x.contains("Connect Zoho Desk again")),
        "{v}"
    );
    s.zoho.desk().signed_out = false;
    s.later().await?;
    s.turn().await?;
    assert_eq!(s.zoho.ticket(0).comments.len(), 1, "nothing was lost");
    assert_eq!(s.c.ok("GET", DESK, None).await?["last_error"], Value::Null);
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn tests_say_so_and_secrets_stay_secret() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let t = s
        .tickets
        .test(&TestInput::default(), &Actor::system("Dana"))
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    assert_eq!(t.number, "101");
    let t = s.zoho.ticket(0);
    assert!(t.text("subject").starts_with("[Sentinel test]"), "{t:?}");
    assert_eq!((t.text("status"), t.comments.len()), ("Closed", 1));

    for v in [
        s.c.ok("GET", DESK, None).await?,
        s.c.ok("GET", "/api/v2/audit?limit=50", None).await?,
    ] {
        let v = v.to_string();
        assert!(!v.contains("s3cret") && !v.contains("r3fresh"), "{v}");
    }
    let bad = json!({"enabled": true, "contact_email": "x", "wait_from": "bad",
                     "routes": [{"when": {"kind": "time_period", "id": 1}, "to": {"department": {"id": "11"}}}],
                     "fields": [{"id": "status", "value": "Closed"}]});
    let r = s.c.send("PUT", DESK, Some(bad)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&String> = r.body["error"]["fields"]
        .as_object()
        .map(|f| f.keys().collect())
        .unwrap_or_default();
    assert_eq!(
        fields,
        ["contact_email", "fields", "otherwise", "routes", "wait_from"],
        "{}",
        r.body
    );

    // Nobody but administrators, and only after a recent code.
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 day'")
        .execute(s.db.store.pool())
        .await?;
    let r = s.c.send("DELETE", DESK, None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    s.tickets
        .disconnect(&Actor::system("test"), &Origin::default())
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let v = s.c.ok("GET", DESK, None).await?;
    assert_eq!(
        (&v["connected"], &v["contact_email"]),
        (&json!(false), &json!("sentinel@example.org")),
        "{v}"
    );

    // Someone limited to one site manages settings there at most, and this
    // is about every site.
    for q in [
        "UPDATE sessions SET mfa_at = now()",
        "UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')",
        "INSERT INTO role_grants (role_id, permissions, everywhere) SELECT id, '{settings.manage}', true FROM roles WHERE name = 'Viewer'",
    ] {
        sqlx::query(q).execute(s.db.store.pool()).await?;
    }
    s.c.ok("GET", DESK, None).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id)
         SELECT u.id, (SELECT max(id) FROM folders) FROM users u",
    )
    .execute(s.db.store.pool())
    .await?;
    let connect = json!({"data_center": "us", "client_id": "a", "client_secret": "b", "code": "c"});
    for (method, path, body) in [
        ("GET", "", None),
        ("PUT", "", Some(json!({"enabled": true}))),
        ("DELETE", "", None),
        ("POST", "/connect", Some(connect)),
        ("POST", "/test", Some(json!({}))),
        ("GET", "/organizations", None),
        ("GET", "/departments", None),
        ("GET", "/departments/11/people", None),
        ("GET", "/departments/11/fields", None),
    ] {
        let r = s.c.send(method, &format!("{DESK}{path}"), body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn a_rule_fills_in_fields_and_a_lost_value_costs_only_itself() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let field = |id: &str, name: &str, value: &str| json!({"id": id, "name": name, "value": value});
    let set = json!({
        "enabled": true, "contact_email": "sentinel@example.org",
        "fields": [field("cf_type", "Type", "Incident"), field("cf_area", "Area", "Other")],
        "routes": [{"when": {"kind": "host", "ids": [s.host]},
                    "to": {"department": {"id": "11", "name": "IT"}, "assignee": {"id": "55", "name": "Alex Kim"},
                           "fields": [field("cf_area", "Area", "Network"), field("cf_kind", "Kind", "Wired")]}}],
        "otherwise": {"department": {"id": "11", "name": "IT"}},
    });
    let v = s.c.ok("PUT", DESK, Some(set)).await?;
    assert_eq!(v["routes"][0]["to"]["fields"][1]["value"], "Wired", "{v}");
    s.zoho.desk().no_value = Some("Wired");
    s.is(300, HostState::Down).await?;
    s.turn().await?;
    let t = s.zoho.ticket(0);
    assert_eq!(
        t.fields["cf"],
        json!({"cf_type": "Incident", "cf_area": "Network"})
    );
    assert_eq!(t.text("assigneeId"), "55", "the person stays");
    let events = s.timeline().await?;
    let note = events
        .iter()
        .find(|e| e["kind"] == "ticket")
        .cloned()
        .unwrap_or_default();
    assert!(
        note["text"]
            .as_str()
            .is_some_and(|x| x.contains("did not take Kind for IT")),
        "{note}"
    );
    let audit = s.c.ok("GET", "/api/v2/audit?limit=50", None).await?.to_string();
    assert!(audit.contains("Area: Network, Kind: Wired"), "{audit}");
    Ok(s.db.drop_db().await?)
}
