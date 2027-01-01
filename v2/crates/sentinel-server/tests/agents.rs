//! Agents that come in (phase 5, B1): install tokens, matching a machine with
//! a host, waiting for approval, copied machines, revoking; and what they
//! report (B2). Against a test
//! database; skips without one (see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_core::agent::frame::{Header, KeyPair, PublicKey, Stamp, Unverified, open_answer, seal};
use sentinel_core::agent::messages::{
    Answer, Ask, Average, Done, Enroll, Enrolled, Is, Late, Leave, Machine, Os, Outcome, Own, Refusal,
    Report, ToDo, Value as Now, Wait, What, Why,
};
use sentinel_core::agent::token::InstallToken;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::agents::reach;
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{Ingest, IngestConfig, Judge};
use sentinel_server::push::PushIntake;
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
        let push = PushIntake::new(Ingest::start(store.clone(), IngestConfig::default()));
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

    /// Makes an install token; `more` changes what is asked for.
    async fn token(&mut self, more: Value) -> Result<String> {
        let mut ask = json!({"name": "Servers at HQ", "folder_id": 1});
        for (k, v) in more.as_object().into_iter().flatten() {
            ask[k] = v.clone();
        }
        let made = self.ok("POST", "/api/v2/agents/tokens", Some(ask)).await?;
        let token = made["token"].as_str().ok_or_else(|| anyhow!("no token"))?;
        Ok(token.to_owned())
    }

    /// The agents as the page shows them: hostname, state, reason, host.
    async fn agents(&mut self) -> Result<Vec<Value>> {
        let all = self.ok("GET", "/api/v2/agents", None).await?;
        Ok(all.as_array().cloned().unwrap_or_default())
    }

    /// The one agent in this state.
    async fn agent(&mut self, state: &str) -> Result<Value> {
        let mut all = self.agents().await?;
        all.retain(|a| a["state"] == state);
        anyhow::ensure!(all.len() == 1, "{state}: {all:?}");
        Ok(all.remove(0))
    }

    async fn audited(&self, action: &str) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = $1")
                .bind(action)
                .fetch_one(self.state.store.pool())
                .await?,
        )
    }

    async fn hosts(&self) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM hosts WHERE check_mode = 'agent'")
                .fetch_one(self.state.store.pool())
                .await?,
        )
    }
}

/// A server with an agent.
#[derive(Debug)]
struct Server {
    key: KeyPair,
    sentinel: PublicKey,
    machine: Machine,
    address: &'static str,
    copied: bool,
    run: u64,
    number: u64,
}

impl Server {
    /// `n` makes its UUID and network card.
    fn new(token: &str, name: &str, n: u8) -> Result<Self> {
        Ok(Self {
            key: KeyPair::generate()?,
            sentinel: token.parse::<InstallToken>()?.server,
            machine: Machine {
                hostname: name.into(),
                os: Os::Linux,
                os_name: "Debian GNU/Linux 13 (trixie)".into(),
                kernel: "6.12.0".into(),
                arch: "x86_64".into(),
                uuid: Some(format!("4c4c4544-0051-3010-8052-b4c04f4b31{n:02x}")),
                macs: vec![[0x52, 0x54, 0, 1, 2, n]],
                address: None,
            },
            address: "10.20.4.11",
            copied: false,
            run: 1,
            number: 100,
        })
    }

    /// Sends the next message; the header with the answer.
    async fn say<A: Ask>(&mut self, c: &Client, message: &A) -> Result<Answer<A::Reply>> {
        self.number += 1;
        self.say_as(c, message, self.number).await
    }

    async fn say_as<A: Ask>(&self, c: &Client, message: &A, number: u64) -> Result<Answer<A::Reply>> {
        self.say_to(&c.state, message, number).await
    }

    async fn say_to<A: Ask>(&self, state: &AppState, message: &A, number: u64) -> Result<Answer<A::Reply>> {
        let stamp = Stamp {
            run: self.run,
            number,
            time: i64::try_from(number)?,
        };
        let frame = seal(&self.key, &self.sentinel, stamp, message)?;
        let asked: Header = *Unverified::parse(&frame)?.claims();
        let (status, body) = post(state, self.address, frame).await?;
        anyhow::ensure!(
            status == StatusCode::OK,
            "{status}: {}",
            String::from_utf8_lossy(&body)
        );
        Ok(open_answer::<A>(&body, &self.sentinel, &asked)?.1)
    }

    async fn enroll(&mut self, c: &Client, token: Option<&str>) -> Result<Answer<Enrolled>> {
        let ask = Enroll {
            token: token.map(str::to_owned),
            version: "0.1.0".into(),
            copied: self.copied,
            program: None,
            update_failed: None,
            machine: self.machine.clone(),
        };
        self.say(c, &ask).await
    }

    async fn report(&mut self, c: &Client) -> Result<Answer<sentinel_core::agent::messages::Taken>> {
        let report = Report {
            at: 0,
            values: Vec::new(),
            minute: Vec::new(),
            agent: Own {
                cpu_percent: 0.1,
                memory_bytes: 9_000_000,
                waiting: 0,
            },
        };
        self.say(c, &report).await
    }
}

/// Bytes to the agents' door, from an address.
async fn post(state: &AppState, from: &str, body: Vec<u8>) -> Result<(StatusCode, Vec<u8>)> {
    let mut req = Request::post("/api/v2/agent")
        .header(header::HOST, "monitor.example.org")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(body))?;
    let addr: SocketAddr = format!("{from}:40000").parse()?;
    req.extensions_mut().insert(ConnectInfo(addr));
    let res = app(state.clone()).oneshot(req).await?;
    let status = res.status();
    Ok((status, res.into_body().collect().await?.to_bytes().to_vec()))
}

fn waits<T>(answer: &Answer<T>) -> bool {
    matches!(answer, Answer::Waiting { .. })
}

/// What the agent is told about why it waits.
fn told<T>(answer: &Answer<T>) -> Option<&str> {
    match answer {
        Answer::Waiting { reason, .. } => reason.as_deref(),
        _ => None,
    }
}

fn refused<T>(answer: &Answer<T>) -> Option<Refusal> {
    match answer {
        Answer::Refused { reason, .. } => Some(*reason),
        _ => None,
    }
}

#[tokio::test]
async fn a_token_lets_one_server_in() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;

    // The first server becomes a host in the token's folder.
    let mut web = Server::new(&token, "web-01", 1)?;
    assert!(matches!(web.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let agent = c.agent("trusted").await?;
    assert_eq!(agent["host"]["name"], "web-01");
    assert_eq!(
        (&agent["os"], &agent["address"]),
        (&json!("linux"), &json!("10.20.4.11"))
    );
    // It asks again when it lost the answer; that is not another host.
    assert!(matches!(web.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert!(matches!(web.report(&c).await?, Answer::Ok(_)));

    // The token is used up: the second one waits, and nothing is made for it.
    let mut db1 = Server::new(&token, "db-01", 2)?;
    assert!(waits(&db1.enroll(&c, Some(&token)).await?));
    assert!(waits(&db1.report(&c).await?));
    let waiting = c.agent("waiting").await?;
    assert_eq!(
        (&waiting["reason"], &waiting["host"]),
        (&json!("used_token"), &Value::Null)
    );
    assert_eq!(c.hosts().await?, 1);

    // A person lets it in, under another name.
    let path = format!("/api/v2/agents/{}/approve", waiting["id"]);
    let nothing = c.send("POST", &path, Some(json!({}))).await?;
    assert_eq!(nothing.status, StatusCode::UNPROCESSABLE_ENTITY);
    c.ok("POST", &path, Some(json!({"folder_id": 1, "name": "db-main"})))
        .await?;
    assert!(matches!(db1.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert_eq!(c.hosts().await?, 2);
    let again = c.send("POST", &path, Some(json!({"folder_id": 1}))).await?;
    assert_eq!(again.status, StatusCode::CONFLICT);

    let tokens = c.ok("GET", "/api/v2/agents/tokens", None).await?;
    assert_eq!(
        (&tokens[0]["uses"], &tokens[0]["active"]),
        (&json!(1), &json!(false))
    );
    assert!(!tokens.to_string().contains(&token), "the token is shown once");
    // Both came with it, also the one that a person had to let in.
    for agent in c.agents().await? {
        assert_eq!(agent["token_id"], tokens[0]["id"], "{agent}");
    }
    for (action, times) in [
        ("agent_token.create", 1),
        ("agent.enroll", 1),
        ("agent.approve", 1),
    ] {
        assert_eq!(c.audited(action).await?, times, "{action}");
    }
    let secret: bool = sqlx::query_scalar("SELECT bool_or(position($1 IN detail::TEXT) > 0) FROM audit_log")
        .bind(&token)
        .fetch_one(db.store.pool())
        .await?;
    assert!(!secret, "the audit log has the token");
    Ok(())
}

#[tokio::test]
async fn a_token_that_is_not_good_makes_an_agent_wait() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let many = json!({"max_uses": 5, "networks": ["10.20.4.0/24"]});
    let token = c.token(many).await?;
    let mut server = Server::new(&token, "web-01", 1)?;

    // From another network, and then from its own.
    server.address = "10.20.9.9";
    assert!(waits(&server.enroll(&c, Some(&token)).await?));
    assert_eq!(c.agent("waiting").await?["reason"], "wrong_address");
    server.address = "10.20.4.11";
    assert!(matches!(server.enroll(&c, Some(&token)).await?, Answer::Ok(_)));

    let reason = async |c: &mut Client, n: u8, token: Option<&str>, sentinel: &str| -> Result<String> {
        let mut s = Server::new(sentinel, &format!("app-{n:02}"), n)?;
        assert!(waits(&s.enroll(c, token).await?));
        let waiting = c.agent("waiting").await?;
        let path = format!("/api/v2/agents/{}/revoke", waiting["id"]);
        c.ok("POST", &path, None).await?;
        assert_eq!(refused(&s.enroll(c, token).await?), Some(Refusal::Revoked));
        Ok(waiting["reason"].as_str().unwrap_or_default().to_owned())
    };
    assert_eq!(reason(&mut c, 2, None, &token).await?, "no_token");
    assert_eq!(
        reason(&mut c, 3, Some("snta_other"), &token).await?,
        "unknown_token"
    );
    sqlx::query("UPDATE agent_tokens SET created_at = now() - interval '2 days', expires_at = now() - interval '1 day'")
        .execute(db.store.pool())
        .await?;
    assert_eq!(reason(&mut c, 4, Some(&token), &token).await?, "expired_token");
    let other = c.token(json!({})).await?;
    let id = c.ok("GET", "/api/v2/agents/tokens", None).await?[0]["id"].clone();
    c.ok("DELETE", &format!("/api/v2/agents/tokens/{id}"), None)
        .await?;
    assert_eq!(reason(&mut c, 5, Some(&other), &other).await?, "revoked_token");
    // Nor does one work whose maker may not sign in any more.
    let left = c.token(json!({})).await?;
    sqlx::query("UPDATE users SET disabled = true")
        .execute(db.store.pool())
        .await?;
    let mut s = Server::new(&left, "app-06", 6)?;
    assert!(waits(&s.enroll(&c, Some(&left)).await?));

    // What cannot be a token's limits.
    sqlx::query("UPDATE users SET disabled = false")
        .execute(db.store.pool())
        .await?;
    for wrong in [
        json!({"name": " "}),
        json!({"max_uses": 0}),
        json!({"hours": 2161}),
        json!({"networks": ["10.20.x.x"]}),
        json!({"folder_id": 999}),
        json!({"host_id": 999}),
    ] {
        let mut ask = json!({"name": "x", "folder_id": 1});
        ask.as_object_mut()
            .into_iter()
            .for_each(|o| o.extend(wrong.as_object().cloned().unwrap_or_default()));
        let r = c.send("POST", "/api/v2/agents/tokens", Some(ask)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}: {}", r.body);
    }
    Ok(())
}

#[tokio::test]
async fn a_machine_finds_its_host() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let host = async |c: &mut Client, name: &str, address: &str| -> Result<Value> {
        let body = json!({"folder_id": 1, "name": name, "address": address});
        Ok(c.ok("POST", "/api/v2/hosts", Some(body)).await?["id"].clone())
    };
    let router = host(&mut c, "core-sw-01", "10.20.0.1").await?;
    let files = host(&mut c, "Files", "10.20.4.20").await?;
    let print = host(&mut c, "print-01.example.org", "10.20.4.21").await?;
    let token = c.token(json!({"max_uses": 20})).await?;

    // The router has the address of Files on this server's card.
    sqlx::query("INSERT INTO arp_stays (host_id, address, mac, since) VALUES ($1, '10.20.4.20', '52:54:00:01:02:01', now())")
        .bind(router.as_i64())
        .execute(db.store.pool())
        .await?;
    let mut fs = Server::new(&token, "fs-01", 1)?;
    assert!(matches!(fs.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert_eq!(c.agent("trusted").await?["host"]["id"], files);

    // Only its name says that this is print-01: a person has to.
    let mut p = Server::new(&token, "PRINT-01", 2)?;
    let answer = p.enroll(&c, Some(&token)).await?;
    assert_eq!(told(&answer), Some("same_name"));
    // Who has no token that works does not learn that the name exists.
    let answer = p.enroll(&c, None).await?;
    assert_eq!((waits(&answer), told(&answer)), (true, Some("no_token")));
    assert!(waits(&p.enroll(&c, Some(&token)).await?));
    let waiting = c.agent("waiting").await?;
    assert_eq!(waiting["reason"], "same_name");
    assert_eq!(
        (&waiting["may_be"]["host"]["id"], &waiting["may_be"]["by"]),
        (&print, &json!("name"))
    );
    let path = format!("/api/v2/agents/{}/approve", waiting["id"]);
    c.ok("POST", &path, Some(json!({"host_id": print}))).await?;

    // Installed anew: the same machine with a new key. Windows and some
    // hypervisors write the UUID the other way around.
    let mut again = Server::new(&token, "fs-01", 1)?;
    again.machine.uuid = Some("44454C4C-5100-1030-8052-B4C04F4B3101".into());
    again.machine.macs.clear();
    assert!(waits(&again.enroll(&c, Some(&token)).await?));
    let waiting = c.agent("waiting").await?;
    assert_eq!(
        (&waiting["reason"], &waiting["may_be"]["by"]),
        (&json!("host_has_agent"), &json!("uuid"))
    );
    let path = format!("/api/v2/agents/{}/approve", waiting["id"]);
    c.ok("POST", &path, Some(json!({"host_id": files}))).await?;
    assert!(matches!(again.enroll(&c, None).await?, Answer::Ok(_)));
    assert_eq!(refused(&fs.report(&c).await?), Some(Refusal::Revoked));
    assert_eq!(c.agent("revoked").await?["reason"], "replaced");

    // A token for one host does not turn another host's machine into it.
    let one = c.token(json!({"host_id": router})).await?;
    let mut wrong = Server::new(&one, "fs-01", 1)?;
    assert!(waits(&wrong.enroll(&c, Some(&one)).await?));
    assert_eq!(c.agent("waiting").await?["reason"], "other_host");
    let mut right = Server::new(&one, "something-else", 9)?;
    assert!(matches!(right.enroll(&c, Some(&one)).await?, Answer::Ok(_)));
    Ok(())
}

/// Hosts that people wrote down, before any agent (C8).
#[tokio::test]
async fn a_server_joins_the_host_with_its_name_and_address() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let host = async |c: &mut Client, name: &str, address: &str| -> Result<Value> {
        let body = json!({"folder_id": 1, "name": name, "address": address});
        Ok(c.ok("POST", "/api/v2/hosts", Some(body)).await?["id"].clone())
    };
    let files = host(&mut c, "Files 01", "10.20.4.20").await?;
    let mail = host(&mut c, "Mail 01", "10.20.4.21").await?;
    let shop = host(&mut c, "Webshop", "10.20.4.22").await?;
    let token = c.token(json!({"max_uses": 20})).await?;
    let server = |name: &str, n: u8, address: &str| -> Result<Server> {
        let mut server = Server::new(&token, name, n)?;
        server.machine.address = Some(address.parse()?);
        Ok(server)
    };
    let who = async |c: &mut Client, name: &str| -> Result<Value> {
        let mut all = c.agents().await?;
        all.retain(|a| a["hostname"] == name);
        all.pop().ok_or_else(|| anyhow!("no {name}"))
    };

    // Both are the same: in, without a question.
    let mut fs = server("files-01.example.org", 1, "10.20.4.20")?;
    // It needs a token all the same.
    assert_eq!(told(&fs.enroll(&c, None).await?), Some("no_token"));
    assert!(matches!(fs.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let agent = who(&mut c, "files-01.example.org").await?;
    assert_eq!((&agent["host"]["id"], &agent["joined"]), (&files, &json!(true)));

    // One of them: a person has to say.
    let mut other = server("mail-01", 2, "10.20.4.99")?;
    assert_eq!(told(&other.enroll(&c, Some(&token)).await?), Some("same_name"));
    let mut other = server("app-07", 3, "10.20.4.22")?;
    assert_eq!(told(&other.enroll(&c, Some(&token)).await?), Some("same_address"));
    let agent = who(&mut c, "app-07").await?;
    // Behind a router all of them speak from one address, and have their own.
    assert_eq!(
        (&agent["address"], &agent["own_address"]),
        (&json!("10.20.4.11"), &json!("10.20.4.22"))
    );
    assert_eq!(
        (&agent["may_be"]["host"]["id"], &agent["may_be"]["by"]),
        (&shop, &json!("address"))
    );
    // An address that every machine has says nothing.
    let mut new = server("app-08", 4, "127.0.0.1")?;
    assert!(matches!(new.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let agent = who(&mut c, "app-08").await?;
    assert_eq!(
        (&agent["joined"], &agent["own_address"]),
        (&json!(false), &Value::Null)
    );
    // Another site has the address of a host whose agent is there: no question.
    let mut far = server("far-01", 5, "10.20.4.20")?;
    assert!(matches!(far.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert_eq!(who(&mut c, "far-01").await?["joined"], false);
    // The same name and address on another machine: the host has its agent.
    let mut twin = server("files-01", 6, "10.20.4.20")?;
    assert_eq!(
        told(&twin.enroll(&c, Some(&token)).await?),
        Some("host_has_agent")
    );
    // Two hosts at one address.
    host(&mut c, "Webshop test", "10.20.4.22").await?;
    let mut either = server("app-09", 7, "10.20.4.22")?;
    assert_eq!(
        told(&either.enroll(&c, Some(&token)).await?),
        Some("several_hosts")
    );

    // Whoever made the token may not approve agents any more.
    sqlx::query("DELETE FROM user_roles")
        .execute(db.store.pool())
        .await?;
    let mut ms = server("mail-01", 8, "10.20.4.21")?;
    assert_eq!(told(&ms.enroll(&c, Some(&token)).await?), Some("same_name"));
    let by: (i64, String) = sqlx::query_as(
        "SELECT match_host_id, match_by FROM agents WHERE machine_uuid = '4c4c4544-0051-3010-8052-b4c04f4b3108'
            OR machine_uuid = '44454c4c-5100-1030-8052-b4c04f4b3108'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!((json!(by.0), by.1.as_str()), (mail, "name"));
    db.drop_db().await?;
    Ok(())
}

/// Installed again, it is the same machine with a new key (C9).
#[tokio::test]
async fn a_server_that_was_installed_again_takes_its_host_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({"max_uses": 20})).await?;
    let quiet = async |minutes: i32| -> Result<()> {
        sqlx::query(
            "UPDATE agents SET last_seen_at = now() - $1 * interval '1 minute' WHERE state = 'trusted'",
        )
        .bind(minutes)
        .execute(db.store.pool())
        .await?;
        Ok(())
    };
    let mut first = Server::new(&token, "web-01", 1)?;
    first.enroll(&c, Some(&token)).await?;
    let host = c.agent("trusted").await?["host"].clone();

    // The first one still reports: a person has to say. Then it is silent, and
    // the second gets in when it asks again.
    let mut second = Server::new(&token, "web-01", 1)?;
    assert_eq!(
        told(&second.enroll(&c, Some(&token)).await?),
        Some("host_has_agent")
    );
    quiet(5).await?;
    // Not without a token, however silent the first one is.
    assert_eq!(told(&second.enroll(&c, None).await?), Some("no_token"));
    assert!(matches!(second.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let agent = c.agent("trusted").await?;
    assert_eq!((&agent["host"], &agent["joined"]), (&host, &json!(true)));
    assert_eq!(c.agent("revoked").await?["reason"], "replaced");
    assert_eq!(refused(&first.report(&c).await?), Some(Refusal::Revoked));
    assert!(matches!(second.report(&c).await?, Answer::Ok(_)));

    // The package was removed: the agent said that it stops, so nobody waits.
    let mut third = Server::new(&token, "web-01", 1)?;
    second.say(&c, &Leave { why: Why::Shutdown }).await?;
    assert!(waits(&third.enroll(&c, Some(&token)).await?), "it may come back");
    second.say(&c, &Leave { why: Why::Stopped }).await?;
    assert!(matches!(third.enroll(&c, Some(&token)).await?, Answer::Ok(_)));

    // Another machine with its name does not get the host, silent or not.
    quiet(5).await?;
    let mut other = Server::new(&token, "web-01", 2)?;
    assert_eq!(told(&other.enroll(&c, Some(&token)).await?), Some("same_name"));

    // A copy with the agent in it made its own key: it asks, the original goes on.
    let mut copy = Server::new(&token, "web-01", 3)?;
    copy.copied = true;
    assert_eq!(told(&copy.enroll(&c, None).await?), Some("copy"));
    assert!(matches!(third.report(&c).await?, Answer::Ok(_)));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_copied_machine_is_noticed() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({"max_uses": 20})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    web.report(&c).await?;

    // Someone sends an old message again: refused, and no alarm.
    let old = web
        .say_as(
            &c,
            &Wait {
                settings: 0,
                seconds: 1,
            },
            101,
        )
        .await?;
    assert!(matches!(old, Answer::Ok(_)), "a waiting request counts apart");
    let old = web
        .say_as(
            &c,
            &Wait {
                settings: 0,
                seconds: 1,
            },
            101,
        )
        .await?;
    assert_eq!(refused(&old), Some(Refusal::OldNumber));

    // The copy starts with the same key, and then the first speaks again.
    let mut copy = Server {
        key: KeyPair::from_secret(&web.key.secret()),
        machine: web.machine.clone(),
        address: "10.20.4.99",
        run: 2,
        ..Server::new(&token, "web-01", 1)?
    };
    copy.number = 200;
    assert!(matches!(copy.report(&c).await?, Answer::Ok(_)));
    web.number = 300;
    assert_eq!(refused(&web.report(&c).await?), Some(Refusal::NewKey));
    assert_eq!(refused(&copy.report(&c).await?), Some(Refusal::NewKey));
    let agent = c.agent("renew").await?;
    assert_eq!(agent["reason"], "clone");
    let mut from: Vec<&str> = agent["addresses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    from.sort_unstable();
    assert_eq!(from, ["10.20.4.11", "10.20.4.99"]);
    assert_eq!(c.audited("agent.cloned").await?, 1);

    // Each makes a key. Both wait, although the token is good.
    let mut web = Server::new(&token, "web-01", 1)?;
    let mut copy = Server::new(&token, "web-01", 7)?;
    copy.address = "10.20.4.99";
    assert!(waits(&web.enroll(&c, Some(&token)).await?));
    assert!(waits(&copy.enroll(&c, Some(&token)).await?));
    let mut waiting = c.agents().await?;
    waiting.retain(|a| a["state"] == "waiting");
    assert_eq!(waiting.len(), 2);
    assert!(waiting.iter().all(|a| a["reason"] == "clone"), "{waiting:?}");

    // A person picks the real one; the copy still waits.
    let real = waiting
        .iter()
        .find(|a| a["address"] == "10.20.4.11")
        .ok_or_else(|| anyhow!("gone"))?;
    let path = format!("/api/v2/agents/{}/approve", real["id"]);
    c.ok(
        "POST",
        &path,
        Some(json!({"host_id": real["may_be"]["host"]["id"]})),
    )
    .await?;
    assert!(matches!(web.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert!(waits(&copy.enroll(&c, Some(&token)).await?));
    assert_eq!(c.agent("waiting").await?["reason"], "same_name");
    Ok(())
}

#[tokio::test]
async fn trust_can_be_taken_away() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({"max_uses": 20})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let id = c.agent("trusted").await?["id"].clone();

    // It makes a new key, and waits with it.
    c.ok("POST", &format!("/api/v2/agents/{id}/new-key"), None)
        .await?;
    assert_eq!(refused(&web.report(&c).await?), Some(Refusal::NewKey));
    let mut renewed = Server::new(&token, "web-01", 1)?;
    assert!(waits(&renewed.enroll(&c, None).await?));
    let new = c.agent("waiting").await?;
    assert_eq!(new["may_be"]["by"], "uuid");
    let path = format!("/api/v2/agents/{}/approve", new["id"]);
    c.ok(
        "POST",
        &path,
        Some(json!({"host_id": new["may_be"]["host"]["id"]})),
    )
    .await?;
    assert!(matches!(renewed.report(&c).await?, Answer::Ok(_)));

    let revoke = format!("/api/v2/agents/{}/revoke", new["id"]);
    c.ok("POST", &revoke, None).await?;
    assert_eq!(refused(&renewed.report(&c).await?), Some(Refusal::Revoked));
    assert_eq!(
        refused(&renewed.enroll(&c, Some(&token)).await?),
        Some(Refusal::Revoked)
    );
    assert_eq!(c.audited("agent.revoke").await?, 1);

    // Installed again, it makes another key, and the token lets that one in.
    let mut back = Server::new(&token, "web-01", 1)?;
    assert!(matches!(back.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    assert_eq!(c.agent("trusted").await?["host"], new["may_be"]["host"]);

    // A host that is gone takes its agent along; the machine may ask again.
    let host = new["may_be"]["host"]["id"].clone();
    c.ok("DELETE", &format!("/api/v2/hosts/{host}"), None).await?;
    assert_eq!(refused(&renewed.report(&c).await?), Some(Refusal::NotEnrolled));

    // Who may only look sees agents of hosts, and none that wait.
    let mut stranger = Server::new(&token, "app-09", 9)?;
    stranger.enroll(&c, None).await?;
    let viewer = "UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')";
    sqlx::query(viewer).execute(db.store.pool()).await?;
    assert_eq!(c.agents().await?.len(), 0);
    let tokens = c.send("GET", "/api/v2/agents/tokens", None).await?;
    assert_eq!(tokens.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn strangers_get_nothing() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;

    // Not a frame, or one for another server: no signed answer.
    let (status, _) = post(&c.state, "10.20.4.11", b"hello".to_vec()).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut lost = Server::new(&token, "web-01", 1)?;
    lost.sentinel = KeyPair::generate()?.public();
    assert!(lost.enroll(&c, Some(&token)).await.is_err());
    assert_eq!(c.agents().await?.len(), 0);

    // New keys from one address: at most a few a minute.
    let mut made = 0;
    for n in 0..40 {
        let mut s = Server::new(&token, &format!("x-{n}"), n)?;
        s.address = "10.20.4.66";
        if s.enroll(&c, None).await.is_err() {
            break;
        }
        made += 1;
    }
    assert_eq!(made, sentinel_server::push::MISSES_PER_MINUTE);
    Ok(())
}

/// A report with the CPU, `ago` milliseconds before it is sent.
fn cpu(server: &Server, ago: i64, percent: f64) -> Result<Report> {
    let metric = || "cpu_pct".to_owned();
    Ok(Report {
        at: i64::try_from(server.number + 1)? - ago,
        values: vec![Now {
            metric: metric(),
            instance: String::new(),
            is: Is::Number(percent),
        }],
        minute: vec![Average {
            metric: metric(),
            instance: String::new(),
            average: percent,
            highest: None,
        }],
        agent: Own {
            cpu_percent: 0.1,
            memory_bytes: 9_000_000,
            waiting: 0,
        },
    })
}

/// The CPU in the graphs, oldest first: how many minutes ago, and how much.
async fn graph(c: &Client) -> Result<Vec<(i64, f64)>> {
    if let Some(ingest) = &c.state.push.ingest {
        ingest.flush().await;
    }
    Ok(sqlx::query_as(
        "SELECT (extract(epoch FROM now() - m.at) / 60)::BIGINT, m.value
         FROM metrics m JOIN series s ON s.id = m.series_id
         WHERE s.metric = 'cpu_pct' AND s.service = '@device' ORDER BY m.at",
    )
    .fetch_all(c.state.store.pool())
    .await?)
}

async fn cpu_now(c: &Client) -> Result<Option<f64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM device_values WHERE metric = 'cpu_pct'")
            .fetch_optional(c.state.store.pool())
            .await?,
    )
}

#[tokio::test]
async fn reports_become_values_and_graphs() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;

    // The test's agents have a clock that is off by decades.
    let report = cpu(&web, 0, 40.0)?;
    let Answer::Ok(taken) = web.say(&c, &report).await? else {
        anyhow::bail!("not taken");
    };
    assert!(taken.late.reports > 0);
    assert_eq!(cpu_now(&c).await?, Some(40.0));
    assert_eq!(graph(&c).await?, [(0, 40.0)]);

    // The same message again changes nothing.
    let again = web.say_as(&c, &report, web.number).await?;
    assert_eq!(refused(&again), Some(Refusal::OldNumber));

    // From while the server was away: history, and not how it is now.
    let late = Late {
        reports: vec![cpu(&web, 120 * 60_000, 99.0)?, cpu(&web, 60 * 60_000, 98.0)?],
    };
    assert!(matches!(web.say(&c, &late).await?, Answer::Ok(_)));
    assert_eq!(graph(&c).await?, [(120, 99.0), (60, 98.0), (0, 40.0)]);
    assert_eq!(cpu_now(&c).await?, Some(40.0));
    let problems: i64 = sqlx::query_scalar("SELECT count(*) FROM problems")
        .fetch_one(c.state.store.pool())
        .await?;
    assert_eq!(problems, 0);

    // Of a paused host nothing is kept, and its agent need not keep it either.
    sqlx::query("UPDATE hosts SET state = 'paused' WHERE check_mode = 'agent'")
        .execute(c.state.store.pool())
        .await?;
    let paused = cpu(&web, 0, 70.0)?;
    assert!(matches!(web.say(&c, &paused).await?, Answer::Ok(_)));
    assert_eq!((graph(&c).await?.len(), cpu_now(&c).await?), (3, Some(40.0)));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_busy_server_takes_it_later() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;

    // A queue with one place, which is taken.
    let ingest = Ingest::start(
        c.state.store.clone(),
        IngestConfig {
            capacity: 1,
            ..IngestConfig::default()
        },
    );
    c.state.push = PushIntake::new(ingest.clone());
    let place = ingest.room()?;
    let report = cpu(&web, 0, 40.0)?;
    assert!(matches!(web.say(&c, &report).await?, Answer::Later { .. }));
    drop(place);
    // The very same message is good the next time: nothing of it was kept.
    assert_eq!(cpu_now(&c).await?, None);
    let again = web.say_as(&c, &report, web.number).await?;
    assert!(matches!(again, Answer::Ok(_)));
    assert_eq!(graph(&c).await?, [(0, 40.0)]);

    // An agent that sends without end is told to wait; others are not.
    let mut later = false;
    for _ in 0..25 {
        later = matches!(web.report(&c).await?, Answer::Later { .. });
    }
    assert!(later);
    let token = c.token(json!({})).await?;
    let mut mail = Server::new(&token, "mail-01", 2)?;
    mail.enroll(&c, Some(&token)).await?;
    assert!(matches!(mail.report(&c).await?, Answer::Ok(_)));
    db.drop_db().await?;
    Ok(())
}

/// A waiting request hears of new settings, and that trust is gone.
#[tokio::test]
async fn a_waiting_request_is_answered_when_there_is_something() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    assert!(matches!(web.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let asks = |settings, seconds| Wait { settings, seconds };

    // Without settings it gets them at once.
    let Answer::Ok(ToDo {
        settings: Some(first),
        ..
    }) = web.say(&c, &asks(0, 50)).await?
    else {
        anyhow::bail!("no settings");
    };
    assert_eq!(first.report_seconds, 30);
    // With them it waits, as long as it said.
    let began = std::time::Instant::now();
    let nothing = web.say(&c, &asks(first.version, 1)).await?;
    assert_eq!(nothing, Answer::Ok(ToDo::default()));
    assert!(began.elapsed() >= std::time::Duration::from_secs(1));

    // Someone changes the setting on the folder above, while it waits.
    let agent = c.agent("trusted").await?;
    let changed = std::time::Instant::now();
    sqlx::query("INSERT INTO folder_settings (folder_id, key, value) VALUES (1, 'agent.report_interval_seconds', '60')")
        .execute(c.state.store.pool())
        .await?;
    let Answer::Ok(ToDo {
        settings: Some(new), ..
    }) = web.say(&c, &asks(first.version, 50)).await?
    else {
        anyhow::bail!("no new settings");
    };
    assert_eq!(new.report_seconds, 60);
    assert!(changed.elapsed() < std::time::Duration::from_secs(5));

    // Revoked while it waits.
    let revoke = format!("/api/v2/agents/{}/revoke", agent["id"]);
    let wait = asks(new.version, 50);
    let state = c.state.clone();
    let waits = async {
        web.number += 1;
        let answer = web.say_to(&state, &wait, web.number).await;
        anyhow::Ok((answer?, std::time::Instant::now()))
    };
    let revokes = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        c.ok("POST", &revoke, None).await?;
        anyhow::Ok(std::time::Instant::now())
    };
    let ((answer, heard), done) = tokio::try_join!(waits, revokes)?;
    assert_eq!(answer, Answer::Later { seconds: 1 });
    assert!(heard.saturating_duration_since(done) < std::time::Duration::from_secs(2));
    assert_eq!(refused(&web.say(&c, &wait).await?), Some(Refusal::Revoked));
    db.drop_db().await?;
    Ok(())
}

/// An agent that goes silent is one problem, which says what is known.
#[tokio::test]
async fn a_silent_agent_is_one_problem() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let ingest = c.state.push.ingest.clone().ok_or_else(|| anyhow!("no ingest"))?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    assert!(matches!(web.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    let pool = c.state.store.pool().clone();
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(&pool)
        .await?;
    let says = async |service: &str| -> Result<(String, String)> {
        Ok(
            sqlx::query_as("SELECT state, output FROM check_status WHERE host_id = $1 AND service = $2")
                .bind(host)
                .bind(service)
                .fetch_one(&pool)
                .await?,
        )
    };
    assert!(matches!(web.report(&c).await?, Answer::Ok(_)));
    ingest.flush().await;
    assert_eq!(says("").await?.0, "UP");
    assert_eq!(says("Agent reports").await?.0, "OK");

    // Nobody can delete it while there is an agent.
    let id: i64 = sqlx::query_scalar("SELECT id FROM services WHERE host_id = $1")
        .bind(host)
        .fetch_one(&pool)
        .await?;
    let refused = c.send("DELETE", &format!("/api/v2/services/{id}"), None).await?;
    assert_eq!(refused.status, StatusCode::CONFLICT);

    // What the agent finds depends on it.
    sqlx::query("INSERT INTO services (host_id, name, kind, params) VALUES ($1, 'Disk', 'agent', '{\"part\": \"disk\"}')")
        .bind(host)
        .execute(&pool)
        .await?;
    let links: Vec<(i64, bool)> = sqlx::query_as("SELECT depends_on_id, automatic FROM service_links")
        .fetch_all(&pool)
        .await?;
    assert_eq!(links, [(id, true)]);

    let list = async |c: &mut Client| c.agent("trusted").await.map(|a| a["silent"].clone());
    assert_eq!(list(&mut c).await?, false);
    sqlx::query("UPDATE agents SET last_seen_at = now() - interval '2 minutes'")
        .execute(&pool)
        .await?;
    assert_eq!(list(&mut c).await?, true);

    // Three reports are missing.
    let now = jiff::Timestamp::now().as_second();
    let mut judge = Judge::default();
    assert_eq!(judge.sweep_stale(&c.state.store, now + 60).await?, 0);
    assert_eq!(judge.sweep_stale(&c.state.store, now + 95).await?, 2);
    let (state, output) = says("Agent reports").await?;
    assert_eq!(state, "CRITICAL");
    assert!(output.starts_with("No report for 1 min 3"), "{output}");
    assert_eq!(says("").await?.0, "DOWN");

    // It comes back, and then the host is shut down on purpose.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(matches!(web.report(&c).await?, Answer::Ok(_)));
    ingest.flush().await;
    let left: Option<String> = sqlx::query_scalar("SELECT left_why FROM agents")
        .fetch_one(&pool)
        .await?;
    assert_eq!(left, None);
    let bye = Leave { why: Why::Shutdown };
    assert!(matches!(web.say(&c, &bye).await?, Answer::Ok(_)));
    assert_eq!(judge.sweep_stale(&c.state.store, now + 200).await?, 2);
    for check in ["", "Agent reports"] {
        let output = says(check).await?.1;
        assert!(
            output.starts_with("The host was shut down or restarted on purpose."),
            "{output}"
        );
    }
    db.drop_db().await?;
    Ok(())
}

/// A report as a small Linux server sends it.
fn server(from: &Server, disks: &[(&str, f64)], uptime: f64) -> Result<Report> {
    let mut report = cpu(from, 0, 10.0)?;
    let mut add = |metric: &str, instance: &str, value| {
        report.values.push(Now {
            metric: metric.to_owned(),
            instance: instance.to_owned(),
            is: Is::Number(value),
        });
    };
    add("memory_pct", "", 40.0);
    add("swap_pct", "", 5.0);
    add("uptime", "", uptime);
    for (name, used) in disks {
        add("storage_pct", name, *used);
    }
    Ok(report)
}

/// Services of the host, with the state of each.
async fn checks(c: &Client) -> Result<Vec<(String, String)>> {
    if let Some(ingest) = &c.state.push.ingest {
        ingest.flush().await;
    }
    Ok(sqlx::query_as(
        "SELECT s.name, coalesce(c.state, 'PENDING') FROM services s
         LEFT JOIN check_status c ON c.host_id = s.host_id AND c.service = s.name ORDER BY s.name",
    )
    .fetch_all(c.state.store.pool())
    .await?)
}

/// "Remove the agent" leaves nothing of it but the history (C11).
#[tokio::test]
async fn a_removed_agent_takes_its_checks_along() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({"max_uses": 5})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host = c.agent("trusted").await?["host"]["id"].clone();
    let own = json!({"name": "Website", "kind": "tcp", "params": {"port": 443}});
    c.ok("POST", &format!("/api/v2/hosts/{host}/services"), Some(own))
        .await?;
    let disks = [("/", 40.0)];
    web.say(&c, &server(&web, &disks, 3_000.0)?).await?;
    let names = async |c: &Client| -> Result<Vec<String>> {
        Ok(checks(c).await?.into_iter().map(|(n, _)| n).collect())
    };
    let before = names(&c).await?;
    assert!(before.len() > 5, "{before:?}");

    let about = c.ok("GET", &format!("/api/v2/hosts/{host}/server"), None).await?;
    let path = format!("/api/v2/agents/{}/revoke", about["agent_id"]);
    c.ok("POST", &path, None).await?;
    assert_eq!(names(&c).await?, ["Website"]);
    let offers = c.ok("GET", &format!("/api/v2/hosts/{host}/offers"), None).await?;
    assert_eq!(offers["offers"], json!([]));
    // It has no address, so nothing says whether it is up. It is not down.
    let now = c.ok("GET", &format!("/api/v2/hosts/{host}"), None).await?;
    assert_eq!(now["check_mode"], "none");
    assert_eq!(refused(&web.report(&c).await?), Some(Refusal::Revoked));

    // Installed again, it has all of them again.
    let mut back = Server::new(&token, "web-01", 1)?;
    assert!(matches!(back.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    back.say(&c, &server(&back, &disks, 3_000.0)?).await?;
    assert_eq!(names(&c).await?, before);
    db.drop_db().await?;
    Ok(())
}

/// A processor that is too busy says which programs use it.
#[tokio::test]
async fn a_busy_server_says_why() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let pool = c.state.store.pool().clone();
    web.say(&c, &server(&web, &[], 90_000.0)?).await?;
    checks(&c).await?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM services WHERE name = 'CPU'")
        .fetch_one(&pool)
        .await?;
    let now = json!({"name": "CPU", "params": {"part": "health", "metric": "cpu_pct", "instance": "",
                     "levels": {"high": {"warning": 90, "critical": 98}, "for_minutes": 0}}});
    c.ok("PUT", &format!("/api/v2/services/{id}"), Some(now)).await?;

    for (busy, said) in [
        (
            99.0,
            "99 %, CRIT at 98 %. Using the most: ffmpeg (container media) 61 %, web 12 %.",
        ),
        (20.0, "20 %."),
    ] {
        let mut report = server(&web, &[], 90_000.0)?;
        for v in report.values.iter_mut().filter(|v| v.metric == "cpu_pct") {
            v.is = Is::Number(busy);
        }
        for v in report.minute.iter_mut().filter(|v| v.metric == "cpu_pct") {
            v.average = busy;
        }
        report.values.push(Now {
            metric: "top_cpu".to_owned(),
            instance: String::new(),
            is: Is::Text("ffmpeg (container media) 61 %, web 12 %".to_owned()),
        });
        web.say(&c, &report).await?;
        checks(&c).await?;
        let output: String = sqlx::query_scalar("SELECT output FROM check_status WHERE service = 'CPU'")
            .fetch_one(&pool)
            .await?;
        assert_eq!(output, said);
    }
    // It is no value of its own.
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM device_values WHERE metric LIKE 'top_%'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(kept, 0);
    Ok(())
}

/// What a host is checked for over SNMP gets no second check (C10).
#[tokio::test]
async fn an_agent_adds_only_what_is_missing() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = c.state.store.pool().clone();
    let host = json!({"folder_id": 1, "name": "files-01", "check_mode": "none"});
    let host = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"].clone();
    let path = format!("/api/v2/hosts/{host}/services");
    let health =
        |metric: &str, instance: &str| json!({"part": "health", "metric": metric, "instance": instance});
    for (name, params) in [
        ("cpu", health("cpu_pct", "")),
        ("Restarts", json!({"part": "restart"})),
        (
            "System disk",
            health("storage_pct", "C:\\ Label:System  Serial Number 1a2b3c4d"),
        ),
    ] {
        let check = json!({"name": name, "kind": "snmp", "params": params});
        c.ok("POST", &path, Some(check)).await?;
    }
    // It has been here for longer than an hour, so what comes now is new.
    sqlx::query("UPDATE hosts SET created_at = now() - interval '1 day'")
        .execute(&pool)
        .await?;

    let token = c.token(json!({"host_id": host})).await?;
    let mut fs = Server::new(&token, "files-01", 1)?;
    fs.enroll(&c, Some(&token)).await?;
    let disks = [("C:", 40.0), ("D:", 40.0)];
    fs.say(&c, &server(&fs, &disks, 3_000.0)?).await?;
    let names: Vec<String> = checks(&c).await?.into_iter().map(|(n, _)| n).collect();
    let want = [
        "Agent reports",
        "Clock",
        "Memory",
        "Restarts",
        "SNMP answers",
        "Storage D:",
        "System disk",
        "cpu",
    ];
    assert_eq!(names, want);

    // Nobody is asked about the others, and who wants both can have them.
    let path = format!("/api/v2/hosts/{host}/offers");
    let offers = c.ok("GET", &path, None).await?;
    let all = offers["offers"].as_array().ok_or_else(|| anyhow!("no offers"))?;
    assert!(all.iter().all(|o| o["status"] != "new"), "{all:?}");
    let watch = json!({"watch": [{"kind": "agent", "metric": "cpu_pct"}]});
    c.ok("POST", &path, Some(watch)).await?;
    let names = checks(&c).await?;
    assert!(names.iter().any(|(n, _)| n == "CPU (agent)"), "{names:?}");
    db.drop_db().await?;
    Ok(())
}

/// The first report brings the checks that are worth having (D2).
#[tokio::test]
async fn a_server_gets_its_checks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let pool = c.state.store.pool().clone();
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(&pool)
        .await?;

    // One that is not whole says nothing yet.
    web.report(&c).await?;
    assert_eq!(checks(&c).await?.len(), 1);

    let two = [("/", 40.0), ("/srv", 96.0)];
    web.say(&c, &server(&web, &two, 300.0)?).await?;
    let found = checks(&c).await?;
    let found: Vec<(&str, &str)> = found.iter().map(|(n, s)| (n.as_str(), s.as_str())).collect();
    assert_eq!(
        found,
        [
            ("Agent reports", "OK"),
            ("CPU", "OK"),
            // Off by decades here, but not for five minutes yet.
            ("Clock", "OK"),
            ("Memory", "OK"),
            ("Restarted", "WARNING"),
            ("Storage /", "OK"),
            ("Storage /srv", "CRITICAL"),
        ]
    );

    // That it started again is only good to know.
    for _ in 0..2 {
        web.say(&c, &server(&web, &two, 330.0)?).await?;
        checks(&c).await?;
    }
    let severity: Vec<(String, String)> =
        sqlx::query_as("SELECT service, severity FROM problems WHERE closed_at IS NULL ORDER BY service")
            .fetch_all(&pool)
            .await?;
    let severity: Vec<(&str, &str)> = severity.iter().map(|(n, s)| (n.as_str(), s.as_str())).collect();
    assert_eq!(severity, [("Restarted", "information"), ("Storage /srv", "high")]);

    // What is not watched is offered, and can be.
    let path = format!("/api/v2/hosts/{host}/offers");
    let offers = c.ok("GET", &path, None).await?;
    let offers = offers["offers"].as_array().ok_or_else(|| anyhow!("no offers"))?;
    let swap = offers.iter().find(|o| o["metric"] == "swap_pct");
    let swap = swap.ok_or_else(|| anyhow!("no swap"))?;
    assert_eq!(
        (&swap["kind"], &swap["status"]),
        (&json!("agent"), &json!("available"))
    );
    let watch = json!({"watch": [{"kind": "agent", "metric": "swap_pct"}]});
    c.ok("POST", &path, Some(watch)).await?;
    // Over SNMP there is no such thing.
    let wrong = json!({"watch": [{"metric": "load_5"}]});
    let wrong = c.send("POST", &path, Some(wrong)).await?;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);

    // It has levels of its own, and goes for good when someone deletes it.
    let id = async |name: &str| -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT id FROM services WHERE name = $1")
            .bind(name)
            .fetch_one(&pool)
            .await?)
    };
    let srv = format!("/api/v2/services/{}", id("Storage /srv").await?);
    let levels = |metric: &str| {
        json!({"name": "Archive", "params": {"part": "health", "metric": metric, "instance": "/srv",
               "levels": {"high": {"warning": 97, "critical": 99}, "for_minutes": 0}}})
    };
    c.ok("PUT", &srv, Some(levels("storage_pct"))).await?;
    let other = c.send("PUT", &srv, Some(levels("cpu_pct"))).await?;
    assert_eq!(other.status, StatusCode::UNPROCESSABLE_ENTITY);
    let memory = format!("/api/v2/services/{}", id("Memory").await?);
    c.send("DELETE", &memory, None).await?;
    web.say(&c, &server(&web, &two, 2_000.0)?).await?;
    let found = checks(&c).await?;
    let state = |name: &str| found.iter().find(|(n, _)| n == name).map(|(_, s)| s.as_str());
    assert_eq!(state("Archive"), Some("OK"));
    assert_eq!(state("Restarted"), Some("OK"));
    assert_eq!(state("Swap"), Some("OK"));
    assert_eq!(state("Memory"), None);

    // A disk that is not there three times in a row is gone; a new one is
    // only offered.
    for _ in 0..4 {
        web.say(&c, &server(&web, &[("/", 40.0), ("/new", 1.0)], 3_000.0)?)
            .await?;
        c.state
            .push
            .ingest
            .as_ref()
            .ok_or_else(|| anyhow!("no ingest"))?
            .flush()
            .await;
    }
    let said: String = sqlx::query_scalar("SELECT output FROM check_status WHERE service = 'Agent reports'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(said, "The agent reports. Not there any more: Archive.");
    let offers = c.ok("GET", &path, None).await?;
    let status = |instance: &str| {
        let all = offers["offers"].as_array()?;
        let found = all
            .iter()
            .find(|o| o["metric"] == "storage_pct" && o["instance"] == instance)?;
        found["status"].as_str().map(str::to_owned)
    };
    assert_eq!(status("/new").as_deref(), Some("new"));
    assert_eq!(status("/srv").as_deref(), Some("gone"));
    assert_eq!(offers["gone"][0]["name"], "Archive");

    // Without reports nothing is known, and only the agent is the problem.
    // It is, from the first moment on: what it found was measured a little before
    // its last report came, so those checks are quiet for longer.
    let now = jiff::Timestamp::now().as_second();
    let last = "UPDATE check_status SET last_check = to_timestamp(l.at),
                       status = jsonb_set(status, '{last_check}', to_jsonb(l.at))
                FROM (SELECT host_id AS h, service AS s,
                             $1::BIGINT - CASE WHEN service IN ('', 'Agent reports') THEN 0 ELSE 5 END AS at
                      FROM check_status) l
                WHERE host_id = l.h AND service = l.s";
    sqlx::query(last).bind(now).execute(&pool).await?;
    let mut judge = Judge::default();
    judge.sweep_stale(&c.state.store, now + 88).await?;
    // How many say that nothing is known, and how many of them stand alone.
    let open = "SELECT count(*), count(*) FILTER (WHERE root_id IS NULL) FROM problems
                WHERE closed_at IS NULL AND output LIKE 'Not known%'";
    let count = async || sqlx::query_as::<_, (i64, i64)>(open).fetch_one(&pool).await;
    assert_eq!(count().await?, (0, 0));
    judge.sweep_stale(&c.state.store, now + 91).await?;
    let (all, alone) = count().await?;
    assert!(all > 3 && alone == 0, "{all}, {alone}");
    let found = checks(&c).await?;
    let state = |name: &str| found.iter().find(|(n, _)| n == name).map(|(_, s)| s.as_str());
    assert_eq!(state("Agent reports"), Some("CRITICAL"));
    assert_eq!(state("CPU"), Some("UNKNOWN"));
    db.drop_db().await?;
    Ok(())
}

/// Services are words: one check for all of them, and one for each that
/// somebody chooses (D3).
#[tokio::test]
async fn services_of_a_server_are_watched() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(c.state.store.pool())
        .await?;
    let with = |web: &Server, backup: &str, trouble: &str| -> Result<Report> {
        let mut report = server(web, &[("/", 40.0)], 90_000.0)?;
        let words = [
            ("service_state", "backup", backup),
            ("service_state", "cron", "running"),
            ("services_trouble", "", trouble),
        ];
        report.values.extend(words.map(|(metric, instance, text)| Now {
            metric: metric.to_owned(),
            instance: instance.to_owned(),
            is: Is::Text(text.to_owned()),
        }));
        Ok(report)
    };
    let failed = with(&web, "failed, exit code 3", "backup (failed, exit code 3)")?;
    web.say(&c, &failed).await?;
    async fn state(c: &Client, name: &str) -> Result<Option<String>> {
        let found = checks(c).await?;
        Ok(found.into_iter().find(|(n, _)| n == name).map(|(_, s)| s))
    }
    assert_eq!(state(&c, "Services").await?.as_deref(), Some("WARNING"));
    assert_eq!(state(&c, "Service backup").await?, None);

    let path = format!("/api/v2/hosts/{host}/offers");
    // Nobody wants to hear of it: the check leaves it out from the next report on.
    let key = json!({"kind": "agent", "metric": "service_state", "instance": "backup"});
    let quiet = |ignore: bool| json!({"hosts": [host], "offer": key, "ignore": ignore});
    let decide = "/api/v2/devices/offers";
    let r = c.send("POST", decide, Some(quiet(true))).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let failed = with(&web, "failed, exit code 3", "backup (failed, exit code 3)")?;
    web.say(&c, &failed).await?;
    assert_eq!(state(&c, "Services").await?.as_deref(), Some("OK"));
    let said: String = sqlx::query_scalar("SELECT output FROM check_status WHERE service = 'Services'")
        .fetch_one(c.state.store.pool())
        .await?;
    assert_eq!(
        said,
        "Every monitored service runs. Not monitored: backup (failed, exit code 3)."
    );
    let r = c.send("POST", decide, Some(quiet(false))).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let failed = with(&web, "failed, exit code 3", "backup (failed, exit code 3)")?;
    web.say(&c, &failed).await?;
    assert_eq!(state(&c, "Services").await?.as_deref(), Some("WARNING"));

    let watch = json!({"watch": [key]});
    c.ok("POST", &path, Some(watch)).await?;
    let failed = with(&web, "failed, exit code 3", "backup (failed, exit code 3)")?;
    web.say(&c, &failed).await?;
    assert_eq!(state(&c, "Service backup").await?.as_deref(), Some("CRITICAL"));
    let values = c.ok("GET", &format!("/api/v2/hosts/{host}/values"), None).await?;
    let values = values.as_array().ok_or_else(|| anyhow!("no values"))?;
    let backup = values.iter().find(|v| v["instance"] == "backup");
    assert_eq!(backup.map(|v| &v["text"]), Some(&json!("failed, exit code 3")));

    let fine = with(&web, "running", "none")?;
    web.say(&c, &fine).await?;
    assert_eq!(state(&c, "Services").await?.as_deref(), Some("OK"));
    assert_eq!(state(&c, "Service backup").await?.as_deref(), Some("OK"));

    // It fails, and somebody takes it off the server: the warning ends with the
    // next report, and it leaves the list once three reports did not have it.
    let failed = with(&web, "restarting", "backup (restarting)")?;
    web.say(&c, &failed).await?;
    assert_eq!(state(&c, "Services").await?.as_deref(), Some("WARNING"));
    let listed = async || -> Result<Vec<String>> {
        let names = "SELECT instance FROM device_values WHERE host_id = $1 AND metric = 'service_state'
                     ORDER BY instance";
        let names = sqlx::query_scalar(names).bind(host);
        Ok(names.fetch_all(c.state.store.pool()).await?)
    };
    for left in [vec!["backup", "cron"], vec!["backup", "cron"], vec!["cron"]] {
        let mut without = with(&web, "", "none")?;
        without.values.retain(|v| v.instance != "backup");
        web.say(&c, &without).await?;
        assert_eq!(state(&c, "Services").await?.as_deref(), Some("OK"));
        assert_eq!(listed().await?, left);
    }
    // Its own check has nothing to look at any more.
    assert_eq!(state(&c, "Service backup").await?.as_deref(), Some("PENDING"));
    // Services that could not be read are not gone.
    for _ in 0..4 {
        let mut unread = with(&web, "", "none")?;
        unread.values.retain(|v| !v.metric.starts_with("service"));
        web.say(&c, &unread).await?;
    }
    assert_eq!(listed().await?, ["cron"]);
    db.drop_db().await?;
    Ok(())
}

/// A person says which files matter; the agent looks at them (D12).
#[tokio::test]
async fn files_of_a_server_are_watched() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(c.state.store.pool())
        .await?;
    let asks = |settings, seconds| Wait { settings, seconds };
    let Answer::Ok(ToDo {
        settings: Some(first),
        ..
    }) = web.say(&c, &asks(0, 1)).await?
    else {
        anyhow::bail!("no settings");
    };
    assert!(first.files.is_empty());

    // Look there first, while the agent has a request waiting.
    let look = format!("/api/v2/hosts/{host}/agent/look");
    let r = c.send("POST", &look, Some(json!({"path": "backup"}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let state = c.state.clone();
    web.number += 2;
    let number = web.number;
    let wait = asks(first.version, 20);
    let answers = async {
        let Answer::Ok(to_do) = web.say_to(&state, &wait, number - 1).await? else {
            anyhow::bail!("nothing to do");
        };
        let asked = to_do.instructions.first().ok_or_else(|| anyhow!("not asked"))?;
        assert_eq!(
            asked.what,
            What::LookAt {
                path: "/srv/*.dump".to_owned()
            }
        );
        let text = json!({"state": "there", "files": 2, "bytes": 30,
            "newest": {"name": "b.dump", "age": 60, "bytes": 10}});
        let done = Done {
            id: asked.id,
            outcome: Outcome::Done {
                text: text.to_string(),
            },
        };
        web.say_to(&state, &done, number).await?;
        anyhow::Ok(())
    };
    let looks = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        c.ok("POST", &look, Some(json!({"path": "/srv/*.dump"}))).await
    };
    let ((), found) = tokio::try_join!(answers, looks)?;
    assert_eq!((&found["state"], &found["files"]), (&json!("there"), &json!(2)));
    assert_eq!(found["newest"]["name"], "b.dump");

    // The check: its agent hears of the path.
    let add = |path: &str| {
        json!({"name": "Database dump", "kind": "agent",
            "params": {"part": "file", "path": path, "older_than": 90_000}})
    };
    let services = format!("/api/v2/hosts/{host}/services");
    let r = c.send("POST", &services, Some(add("../dump"))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let made = c.ok("POST", &services, Some(add("/srv/*.dump"))).await?;
    let Answer::Ok(ToDo {
        settings: Some(new), ..
    }) = web.say(&c, &asks(first.version, 20)).await?
    else {
        anyhow::bail!("no new settings");
    };
    assert_eq!(new.files, ["/srv/*.dump"]);

    // What it finds.
    let with = |web: &Server, path: &str, age: f64| -> Result<Report> {
        let mut report = server(web, &[("/", 40.0)], 90_000.0)?;
        let text = |t: &str| Is::Text(t.to_owned());
        let found = [
            ("file_state", text("there")),
            ("file_count", Is::Number(2.0)),
            ("file_total", Is::Number(30.0)),
            ("file_newest", text("b.dump")),
            ("file_age", Is::Number(age)),
            ("file_size", Is::Number(10.0)),
        ];
        report.values.extend(found.map(|(metric, is)| Now {
            metric: metric.to_owned(),
            instance: path.to_owned(),
            is,
        }));
        Ok(report)
    };
    async fn state_of(c: &Client) -> Result<Option<String>> {
        let found = checks(c).await?;
        Ok(found
            .into_iter()
            .find(|(n, _)| n == "Database dump")
            .map(|(_, s)| s))
    }
    let fine = with(&web, "/srv/*.dump", 60.0)?;
    web.say(&c, &fine).await?;
    assert_eq!(state_of(&c).await?.as_deref(), Some("OK"));
    let old = with(&web, "/srv/*.dump", 90_001.0)?;
    web.say(&c, &old).await?;
    assert_eq!(state_of(&c).await?.as_deref(), Some("WARNING"));

    // Somebody chooses another path.
    let path = format!("/api/v2/services/{}", made["id"]);
    let other = json!({"name": "Database dump", "params": {"part": "file", "path": "/srv/new"}});
    c.ok("PUT", &path, Some(other)).await?;
    let Answer::Ok(ToDo {
        settings: Some(last), ..
    }) = web.say(&c, &asks(new.version, 20)).await?
    else {
        anyhow::bail!("no new settings");
    };
    assert_eq!(last.files, ["/srv/new"]);
    db.drop_db().await?;
    Ok(())
}

/// A new host that answers is pinged from then on; one that somebody changed
/// stays as it is.
#[tokio::test]
async fn a_host_that_answers_is_pinged() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({"max_uses": 5})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.machine.address = Some(web.address.parse()?);
    let mut far = Server::new(&token, "far-01", 2)?;
    far.machine.address = Some("192.168.7.7".parse()?);
    for server in [&mut web, &mut far] {
        assert!(matches!(server.enroll(&c, Some(&token)).await?, Answer::Ok(_)));
    }
    let store = c.state.store.clone();
    let host = async |name: &'static str| -> Result<(i64, String, Option<String>)> {
        Ok(
            sqlx::query_as("SELECT id, check_mode, host(address) FROM hosts WHERE name = $1")
                .bind(name)
                .fetch_one(store.pool())
                .await?,
        )
    };
    let mut conn = store.pool().acquire().await?;
    let (web_id, mode, _) = host("web-01").await?;
    assert_eq!(mode, "agent");
    let reach = sentinel_store::agents::reach(&mut conn, web_id).await?;
    assert_eq!(reach, Some("10.20.4.11".parse()?));
    // Behind address translation Sentinel would ping the router.
    let far_id = host("far-01").await?.0;
    assert_eq!(sentinel_store::agents::reach(&mut conn, far_id).await?, None);

    reach::use_ping(&store, web_id, "10.20.4.11".parse()?).await?;
    assert_eq!(
        host("web-01").await?,
        (web_id, "icmp".into(), Some("10.20.4.11".into()))
    );
    reach::use_ping(&store, web_id, "10.20.4.12".parse()?).await?;
    assert_eq!(host("web-01").await?.2, Some("10.20.4.11".into()));

    // Its own address, once, and no ping: that may be another device here.
    let far_has = async |address: &str| -> Result<bool> {
        for _ in 0..100 {
            if host("far-01").await? == (far_id, "agent".into(), Some(address.into())) {
                return Ok(true);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(false)
    };
    assert!(far_has("192.168.7.7").await?);
    // One that was there before gets it when its agent starts again.
    sqlx::query("UPDATE hosts SET address = NULL WHERE id = $1")
        .bind(far_id)
        .execute(store.pool())
        .await?;
    assert!(matches!(far.enroll(&c, None).await?, Answer::Ok(_)));
    assert!(far_has("192.168.7.7").await?);
    // Neither over what a person wrote, nor one that leads nowhere.
    reach::use_address(&store, far_id, "10.20.4.13".parse()?).await?;
    assert_eq!(host("far-01").await?.2, Some("192.168.7.7".into()));
    sqlx::query("UPDATE hosts SET address = NULL WHERE id = $1")
        .bind(far_id)
        .execute(store.pool())
        .await?;
    for odd in ["127.0.0.1", "169.254.3.4", "fe80::1", "0.0.0.0"] {
        reach::use_address(&store, far_id, odd.parse()?).await?;
    }
    assert_eq!(host("far-01").await?.2, None);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

/// The real agent, over a real connection: it enrolls, reports and stops.
#[tokio::test]
async fn the_agent_and_the_server_understand_each_other() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let service = app(c.state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, service).await });

    let dir = tempfile::tempdir()?;
    let paths = sentinel_agent::config::Paths {
        config: dir.path().join("agent.toml"),
        state: dir.path().into(),
    };
    std::fs::write(&paths.config, format!("server = \"http://{address}\""))?;
    std::fs::write(dir.path().join("install-token"), &token)?;
    let (stop, stopped) = std::sync::mpsc::channel();
    let agent = tokio::task::spawn_blocking(move || sentinel_agent::work(&paths, stopped));

    let memory = async {
        loop {
            let found: Option<f64> =
                sqlx::query_scalar("SELECT value FROM device_values WHERE metric = 'agent_memory'")
                    .fetch_optional(c.state.store.pool())
                    .await?;
            match found {
                Some(bytes) => return anyhow::Ok(bytes),
                None => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            }
        }
    };
    let memory = tokio::time::timeout(std::time::Duration::from_secs(30), memory).await??;
    assert!(memory > 100_000.0);
    // Its request waits: "Check now" is there and back at once.
    let host = c.agent("trusted").await?["host"]["id"].as_i64().unwrap_or(1);
    let calls = c.state.push.calls.clone();
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match calls.ask(host, What::CheckNow, 30) {
                Ok(result) => break result.await,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            }
        }
    });
    assert_eq!(result.await??, Outcome::Done { text: String::new() });
    // The server stops: the waiting request does not hold it.
    calls.close();
    stop.send(false)?;
    assert_eq!(agent.await??, sentinel_agent::engine::End::Stopped);
    assert!(!dir.path().join("install-token").exists());
    let agent = c.agent("trusted").await?;
    assert_eq!(agent["address"], "127.0.0.1");
    server.abort();
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_installer_knows_its_server() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    async fn script(c: &Client, path: &str) -> Result<String> {
        let mut req = Request::get(path)
            .header(header::HOST, "monitor.example.org")
            .body(Body::empty())?;
        let addr: SocketAddr = "10.20.4.11:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(c.state.clone()).oneshot(req).await?;
        assert_eq!(res.status(), StatusCode::OK);
        Ok(String::from_utf8(
            res.into_body().collect().await?.to_bytes().to_vec(),
        )?)
    }
    assert!(
        script(&c, "/install.sh")
            .await?
            .contains("\nserver='http://monitor.example.org'\n")
    );
    // The address in the settings is the one that others reach.
    let url = json!({"changes": {"general.external_url": "https://sentinel.example.org"}});
    c.ok("PUT", "/api/v2/settings", Some(url)).await?;
    assert!(
        script(&c, "/install.sh")
            .await?
            .contains("\nserver='https://sentinel.example.org'\n")
    );
    assert!(
        script(&c, "/install.ps1")
            .await?
            .contains("[string]$Server = 'https://sentinel.example.org',\n")
    );
    let ask = json!({"name": "Servers", "folder_id": 1});
    let made = c.ok("POST", "/api/v2/agents/tokens", Some(ask)).await?;
    assert_eq!(made["address"], "https://sentinel.example.org");
    Ok(())
}

/// What the page of a server shows of its disks (I3).
#[tokio::test]
async fn a_server_says_when_its_disks_are_full() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let pool = c.state.store.pool().clone();
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(&pool)
        .await?;
    let path = format!("/api/v2/hosts/{host}/server");
    let none = c.ok("GET", &path, None).await?;
    assert_eq!(none["disks"], json!([]));

    let three = [("/", 40.0), ("/new", 10.0), ("/var", 80.0)];
    let mut report = server(&web, &three, 90_000.0)?;
    for (metric, bytes) in [("storage_used", 160.0), ("storage_total", 200.0)] {
        report.values.push(Now {
            metric: metric.to_owned(),
            instance: "/var".to_owned(),
            is: Is::Number(bytes),
        });
    }
    web.say(&c, &report).await?;
    // Four days: "/" stays as it is, "/var" gets 5 % fuller each day.
    for (name, from, day) in [("/", 40.0, 0.0), ("/var", 60.0, 5.0)] {
        sqlx::query(
            "INSERT INTO series (host_id, service, metric, instance, kind, unit)
             VALUES ($1, '@device', 'storage_pct', $2, 'gauge', '%')
             ON CONFLICT DO NOTHING",
        )
        .bind(host)
        .bind(name)
        .execute(&pool)
        .await?;
        sqlx::query(
            "INSERT INTO metrics (series_id, at, value)
             SELECT s.id, now() - INTERVAL '4 days' + h * INTERVAL '1 hour', $3 + $4 * h / 24.0
             FROM series s, generate_series(0, 95) h
             WHERE s.host_id = $1 AND s.metric = 'storage_pct' AND s.instance = $2",
        )
        .bind(host)
        .bind(name)
        .bind(from)
        .bind(day)
        .execute(&pool)
        .await?;
    }
    let seen = c.ok("GET", &path, None).await?;
    assert_eq!((&seen["os"], &seen["silent"]), (&json!("linux"), &json!(false)));
    let disk = |i: usize| &seen["disks"][i];
    assert_eq!(
        (&disk(0)["name"], &disk(0)["pace_known"]),
        (&json!("/"), &json!(true))
    );
    assert_eq!(disk(0)["full_in_days"], Value::Null);
    assert_eq!(
        (&disk(1)["name"], &disk(1)["pace_known"]),
        (&json!("/new"), &json!(false))
    );
    assert_eq!(
        (&disk(2)["used_bytes"], &disk(2)["total_bytes"]),
        (&json!(160.0), &json!(200.0))
    );
    let days = disk(2)["full_in_days"].as_f64().unwrap_or_default();
    assert!((3.8..4.2).contains(&days), "{days}");

    // Other hosts have no agent.
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO hosts (folder_id, name, address) VALUES (1, 'sw-01', '10.20.4.2') RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let other = c
        .ok("GET", &format!("/api/v2/hosts/{other}/server"), None)
        .await?;
    assert_eq!(other, Value::Null);
    db.drop_db().await?;
    Ok(())
}

/// The first agent goes alone, the next when it came back, and one that fails
/// says why.
#[tokio::test]
async fn agents_are_updated_one_first() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let web = tempfile::tempdir()?;
    c.state.web_dir = Some(web.path().to_owned());
    let (old, new) = ("a".repeat(64), "b".repeat(64));
    let list =
        format!("Sentinel agent release 1\nnumber 7\nversion 0.1.0\n{new}  linux-amd64/sentinel-agent\n");
    std::fs::create_dir(web.path().join("agent"))?;
    std::fs::write(web.path().join("agent/release.txt"), list)?;

    let token = c.token(json!({"max_uses": 3})).await?;
    let hello = |server: &Server, program: Option<&str>, failed: Option<&str>| Enroll {
        token: Some(token.clone()),
        version: "0.1.0".into(),
        copied: false,
        program: program.map(str::to_owned),
        update_failed: failed.map(str::to_owned),
        machine: server.machine.clone(),
    };
    let mut servers = Vec::new();
    for (n, name) in [(1, "app-01"), (2, "db-01"), (3, "old-01")] {
        let mut server = Server::new(&token, name, n)?;
        // The last has an agent from before there were updates.
        let ask = hello(&server, (n < 3).then_some(old.as_str()), None);
        assert!(matches!(server.say(&c, &ask).await?, Answer::Ok(_)));
        servers.push(server);
    }
    // Without a signature nobody could install it.
    let how = |all: Vec<Value>| -> Vec<String> {
        all.iter()
            .map(|a| a["update"].as_str().unwrap_or("-").to_owned())
            .collect()
    };
    assert_eq!(how(c.agents().await?), ["by_hand", "by_hand", "by_hand"]);
    std::fs::write(web.path().join("agent/release.sig"), "signed\n")?;
    assert_eq!(how(c.agents().await?), ["available", "available", "by_hand"]);

    // Both have a request waiting at the server.
    let settled = Wait {
        settings: 0,
        seconds: 1,
    };
    let mut waits = Vec::new();
    for server in &mut servers[..2] {
        let Answer::Ok(ToDo {
            settings: Some(s), ..
        }) = server.say(&c, &settled).await?
        else {
            anyhow::bail!("no settings");
        };
        waits.push(Wait {
            settings: s.version,
            seconds: 1,
        });
    }
    let begun = c.ok("POST", "/api/v2/agents/update", Some(json!({}))).await?;
    assert_eq!(begun["started"], 2);
    assert_eq!(how(c.agents().await?), ["going", "going", "by_hand"]);
    assert_eq!(c.audited("agent.update").await?, 2);

    let asked = |answer: Answer<ToDo>| match answer {
        Answer::Ok(to_do) => to_do.instructions.first().map(|i| (i.id, i.what.clone())),
        _ => None,
    };
    let (app, db1) = servers.split_at_mut(1);
    let (app, db1) = (&mut app[0], &mut db1[0]);
    let Some((id, What::Update)) = asked(app.say(&c, &waits[0]).await?) else {
        anyhow::bail!("the first was not asked");
    };
    assert_eq!(
        asked(db1.say(&c, &waits[1]).await?),
        None,
        "not before the first came back"
    );
    let done = Done {
        id,
        outcome: Outcome::Done { text: String::new() },
    };
    app.say(&c, &done).await?;
    let ask = hello(app, Some(&new), None);
    app.say(&c, &ask).await?;

    // Now the other, whose new agent does not work.
    let mut second = None;
    for _ in 0..20 {
        second = asked(db1.say(&c, &waits[1]).await?);
        if second.is_some() {
            break;
        }
    }
    let Some((id, What::Update)) = second else {
        anyhow::bail!("the second was not asked");
    };
    let done = Done {
        id,
        outcome: Outcome::Done { text: String::new() },
    };
    db1.say(&c, &done).await?;
    let ask = hello(db1, Some(&old), Some("the one before is back"));
    db1.say(&c, &ask).await?;
    let mut all = c.agents().await?;
    for _ in 0..20 {
        if all[1]["update"] != "going" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        all = c.agents().await?;
    }
    assert_eq!(all[1]["update_failed"], "the one before is back");
    let last = all[2]["id"].clone();
    assert_eq!(how(all), ["current", "failed", "by_hand"]);
    // Nothing for one whose trust is gone.
    c.ok("POST", &format!("/api/v2/agents/{last}/revoke"), None)
        .await?;
    assert_eq!(how(c.agents().await?), ["current", "failed", "-"]);
    Ok(())
}

/// A person says which programs have to run; the agent counts them (D9).
#[tokio::test]
async fn programs_of_a_server_are_watched() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(c.state.store.pool())
        .await?;
    let asks = |settings, seconds| Wait { settings, seconds };
    let Answer::Ok(ToDo {
        settings: Some(first),
        ..
    }) = web.say(&c, &asks(0, 1)).await?
    else {
        anyhow::bail!("no settings");
    };
    assert!(first.programs.is_empty());

    // What runs now, while the agent has a request waiting.
    let state = c.state.clone();
    web.number += 2;
    let number = web.number;
    let wait = asks(first.version, 20);
    let answers = async {
        let Answer::Ok(to_do) = web.say_to(&state, &wait, number - 1).await? else {
            anyhow::bail!("nothing to do");
        };
        let asked = to_do.instructions.first().ok_or_else(|| anyhow!("not asked"))?;
        assert_eq!(asked.what, What::Programs);
        let text = json!([{"name": "nginx", "count": 3, "memory": 4096}]).to_string();
        let done = Done {
            id: asked.id,
            outcome: Outcome::Done { text },
        };
        web.say_to(&state, &done, number).await?;
        anyhow::Ok(())
    };
    let path = format!("/api/v2/hosts/{host}/agent/programs");
    let looks = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        c.ok("POST", &path, None).await
    };
    let ((), found) = tokio::try_join!(answers, looks)?;
    assert_eq!(found, json!([{"name": "nginx", "count": 3, "memory": 4096}]));

    let services = format!("/api/v2/hosts/{host}/services");
    let add = |name: &str| {
        json!({"name": "Web server", "kind": "agent",
            "params": {"part": "program", "program": name, "count_under": 2}})
    };
    let r = c.send("POST", &services, Some(add("/usr/sbin/nginx"))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.ok("POST", &services, Some(add("nginx"))).await?;
    let Answer::Ok(ToDo {
        settings: Some(new), ..
    }) = web.say(&c, &asks(first.version, 20)).await?
    else {
        anyhow::bail!("no new settings");
    };
    assert_eq!((new.programs, new.files), (vec!["nginx".to_owned()], Vec::new()));

    for (count, state) in [(3.0, "OK"), (1.0, "WARNING"), (0.0, "CRITICAL")] {
        let mut report = server(&web, &[("/", 40.0)], 90_000.0)?;
        report.values.push(Now {
            metric: "program_count".to_owned(),
            instance: "nginx".to_owned(),
            is: Is::Number(count),
        });
        web.say(&c, &report).await?;
        let found = checks(&c).await?;
        let is = found.into_iter().find(|(n, _)| n == "Web server").map(|(_, s)| s);
        assert_eq!(is.as_deref(), Some(state), "{count}");
    }
    // Its page draws what is measured of the program, and nothing else of that name.
    sqlx::query(
        "INSERT INTO series (host_id, service, metric, instance, kind)
         SELECT $1, '@device', m, i, 'gauge'
         FROM (VALUES ('program_count', 'nginx'), ('program_memory', 'nginx'), ('storage_pct', 'nginx'),
                      ('program_count', 'cron')) v (m, i)
         ON CONFLICT DO NOTHING",
    )
    .bind(host)
    .execute(c.state.store.pool())
    .await?;
    let mut conn = c.state.store.pool().acquire().await?;
    let drawn = sentinel_store::status::check_series(&mut conn, host, "Web server", 10).await?;
    let mut drawn: Vec<_> = drawn.iter().map(|s| (&*s.metric, &*s.instance)).collect();
    drawn.sort_unstable();
    assert_eq!(drawn, [("program_count", "nginx"), ("program_memory", "nginx")]);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

/// What scripts on a server print is offered, and has graphs when it is a
/// check (E1).
#[tokio::test]
async fn scripts_of_a_server_become_checks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(c.state.store.pool())
        .await?;
    let report = |web: &Server, how: &str| -> Result<Report> {
        let mut report = server(web, &[("/", 40.0)], 90_000.0)?;
        for (metric, instance, text) in [
            ("script_check", "Backup age", how),
            ("script_numbers", "Backup age", "hours=27.5 size=812MB"),
            ("script_state", "backup.sh", "worked, 1 check"),
        ] {
            report.values.push(Now {
                metric: metric.to_owned(),
                instance: instance.to_owned(),
                is: Is::Text(text.to_owned()),
            });
        }
        Ok(report)
    };
    web.say(&c, &report(&web, "ok, Fine")?).await?;
    assert!(checks(&c).await?.iter().all(|(n, _)| n != "Backup age"));
    let offers = format!("/api/v2/hosts/{host}/offers");
    let one = json!({"kind": "agent", "metric": "script_check", "instance": "Backup age"});
    c.ok(
        "POST",
        &offers,
        Some(json!({"watch": [one], "ignore": [], "restore": [], "reason": ""})),
    )
    .await?;
    for (how, state) in [("warning, Late", "WARNING"), ("unknown, No answer", "UNKNOWN")] {
        web.say(&c, &report(&web, how)?).await?;
        let found = checks(&c).await?;
        let is = found.into_iter().find(|(n, _)| n == "Backup age").map(|(_, s)| s);
        assert_eq!(is.as_deref(), Some(state));
    }
    let mut conn = c.state.store.pool().acquire().await?;
    let series = sentinel_store::status::check_series(&mut conn, host, "Backup age", 10).await?;
    let mut series: Vec<_> = series
        .iter()
        .map(|s| (s.metric.as_str(), s.unit.as_str()))
        .collect();
    series.sort_unstable();
    assert_eq!(series, [("hours", ""), ("size", "MB")]);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

/// A person says which words in a log are a problem; the agent searches (D10).
#[tokio::test]
async fn logs_of_a_server_are_searched() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let token = c.token(json!({})).await?;
    let mut web = Server::new(&token, "web-01", 1)?;
    web.enroll(&c, Some(&token)).await?;
    let host: i64 = sqlx::query_scalar("SELECT id FROM hosts WHERE name = 'web-01'")
        .fetch_one(c.state.store.pool())
        .await?;
    let services = format!("/api/v2/hosts/{host}/services");
    let path = "/var/log/app.log";
    let log = |name: &str, path: &str| {
        json!({"name": name, "kind": "agent",
            "params": {"part": "log", "path": path, "warning": ["error"], "ignore": ["0 errors"]}})
    };
    let r = c.send("POST", &services, Some(log("App", "app.log"))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.ok("POST", &services, Some(log("App", path))).await?;
    // One check for each file, also after a change.
    let r = c.send("POST", &services, Some(log("Again", path))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let other = c
        .ok("POST", &services, Some(log("Other", "/var/log/other.log")))
        .await?;
    let other = format!("/api/v2/services/{}", other["id"]);
    let r = c.send("PUT", &other, Some(log("Other", path))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.ok("PUT", &other, Some(log("Renamed", "/var/log/other.log")))
        .await?;

    let ask = Wait {
        settings: 0,
        seconds: 20,
    };
    let Answer::Ok(ToDo {
        settings: Some(new), ..
    }) = web.say(&c, &ask).await?
    else {
        anyhow::bail!("no settings");
    };
    let wanted: Vec<_> = new.logs.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(wanted, [path, "/var/log/other.log"]);
    assert_eq!(new.logs[0].ignore, ["0 errors"]);

    for (age, state) in [(None, "OK"), (Some(60.0), "WARNING"), (Some(4_000.0), "OK")] {
        let mut report = server(&web, &[("/", 40.0)], 90_000.0)?;
        let mut add = |metric: &str, is: Is| {
            report.values.push(Now {
                metric: metric.to_owned(),
                instance: path.to_owned(),
                is,
            });
        };
        add("log_state", Is::Text("there".to_owned()));
        if let Some(age) = age {
            add("log_warning_age", Is::Number(age));
            add(
                "log_warning_line",
                Is::Text("  before\n> a secret error".to_owned()),
            );
        }
        web.say(&c, &report).await?;
        let is = checks(&c).await?.into_iter().find(|(n, _)| n == "App");
        assert_eq!(is.map(|(_, s)| s).as_deref(), Some(state), "{age:?}");
    }
    // The line is for the check, not for the list of values.
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM device_values WHERE text LIKE '%secret%'")
        .fetch_one(c.state.store.pool())
        .await?;
    assert_eq!(kept, 0);
    db.drop_db().await?;
    Ok(())
}
