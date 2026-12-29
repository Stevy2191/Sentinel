//! Copies of device configurations (phase 4, G2 to G4), against a test database (they skip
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
use sentinel_server::configs::Copier;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_simdevice::ssh::host_key;
use sentinel_simdevice::{Cli, ServingSsh, serve_ssh};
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

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

const DAY: i64 = 86_400;

fn now() -> i64 {
    sentinel_server::health::now()
}

/// A time zone in which it is about noon now, so that the nightly copy at 01:00
/// is far away whenever the tests run. A round that is asked for later than it
/// would copy until the real clock gets there.
fn midday_zone() -> String {
    let hour = now().rem_euclid(DAY) / 3_600;
    // West of Greenwich is `+` in these names.
    format!("Etc/GMT{:+}", hour - 12)
}

/// An EdgeSwitch, with the enable password of the credential.
fn edgeswitch() -> Cli {
    Cli {
        enable: Some("example-enable".to_owned()),
        ..Cli::edgeswitch()
    }
}

/// A signed-in client and what copies the devices.
struct Setup {
    db: TestDb,
    c: Client,
    copier: Copier,
}

impl Setup {
    async fn new() -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let mut c = Client::new(&db).await?;
        c.ok(
            "PUT",
            "/api/v2/folders/1/settings/time_zone",
            Some(json!({"value": midday_zone()})),
        )
        .await?;
        let ssh = json!({"name": "config-backup", "kind": "ssh", "user": "sentinel",
                         "password": "example-password", "enable": true, "enable_password": "example-enable",
                         "folders": [1]});
        let made = c.ok("POST", "/api/v2/credentials", Some(ssh)).await?;
        c.ok(
            "PUT",
            "/api/v2/folders/1/settings/ssh.credentials",
            Some(json!({"value": [id(&made)]})),
        )
        .await?;
        let copier = Copier::new(db.store.clone(), c.state.settings.key_ring());
        Ok(Some(Self { db, c, copier }))
    }

    /// A host that is this device.
    async fn host(&mut self, name: &str, system: &str, at: &ServingSsh) -> Result<i64> {
        let body = json!({"name": name, "folder_id": 1, "address": "127.0.0.1", "check": {"mode": "icmp"}});
        let host = id(&self.c.ok("POST", "/api/v2/hosts", Some(body)).await?);
        self.set(host, "ssh.port", json!(at.addr.port())).await?;
        self.set(host, "config.system", json!(system)).await?;
        Ok(host)
    }

    async fn set(&mut self, host: i64, key: &str, value: Value) -> Result<()> {
        let path = format!("/api/v2/hosts/{host}/settings/{key}");
        self.c.ok("PUT", &path, Some(json!({ "value": value }))).await?;
        Ok(())
    }

    /// Copies what is due, and lets the checks say so.
    async fn round(&mut self, at: i64) -> Result<()> {
        self.copier.all(at).await?;
        // Checks that were added are judged in the next round.
        self.copier.all(at).await?;
        Ok(())
    }

    async fn ask(&mut self, host: i64) -> Result<()> {
        self.c
            .ok("POST", &format!("/api/v2/hosts/{host}/config/copy"), None)
            .await?;
        self.round(now()).await
    }

    /// Runs a tool and waits for its end.
    async fn tool(&mut self, ask: Value) -> Result<Value> {
        let run = id(&self.c.ok("POST", "/api/v2/tools/runs", Some(ask)).await?);
        // Ten pings from a device take ten seconds, more on a busy machine.
        for _ in 0..800 {
            let path = format!("/api/v2/tools/runs/{run}");
            let now = self.c.ok("GET", &path, None).await?;
            if now["run"]["status"] != "running" {
                return Ok(now);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        anyhow::bail!("run {run} does not end")
    }

    async fn config(&mut self, host: i64) -> Result<Value> {
        self.c
            .ok("GET", &format!("/api/v2/hosts/{host}/config"), None)
            .await
    }

    /// The names of the rules it breaks.
    async fn broken(&mut self, host: i64) -> Result<Vec<String>> {
        let c = self.config(host).await?;
        let results = c["results"].as_array().into_iter().flatten();
        Ok(results
            .filter(|r| r["ok"] == false)
            .filter_map(|r| r["name"].as_str().map(str::to_owned))
            .collect())
    }

    /// The open problems of a host: check, severity and text.
    async fn problems(&self, host: i64) -> Result<Vec<(String, String, String)>> {
        Ok(sqlx::query_as(
            "SELECT service, severity, output FROM problems WHERE host_id = $1 AND closed_at IS NULL ORDER BY service",
        )
        .bind(host)
        .fetch_all(self.db.store.pool())
        .await?)
    }

    async fn count(&self, sql: &'static str) -> Result<i64> {
        Ok(sqlx::query_scalar(sql).fetch_one(self.db.store.pool()).await?)
    }
}

fn change(device: &ServingSsh, to: impl FnOnce(&mut Cli)) {
    to(&mut device.device.lock().expect("the device"));
}

#[tokio::test]
async fn copies_versions_and_secrets() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let firewall = serve_ssh(Cli::fortigate(), host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    let fw = s.host("fw-annex-01", "fortigate", &firewall).await?;
    let plain =
        json!({"name": "files-01", "folder_id": 1, "address": "10.20.0.9", "check": {"mode": "icmp"}});
    s.c.ok("POST", "/api/v2/hosts", Some(plain)).await?;

    // Both are new, so they do not wait for the night. A server is not on the list.
    s.round(now()).await?;
    let all = s.c.ok("GET", "/api/v2/configs", None).await?;
    let states: Vec<(&Value, &Value, &Value)> = all
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| (&d["host"]["name"], &d["state"], &d["versions"]))
        .collect();
    assert_eq!(
        states,
        [
            (&json!("core-sw-01"), &json!("ok"), &json!(1)),
            (&json!("fw-annex-01"), &json!("ok"), &json!(1))
        ],
        "{all}"
    );
    let first = s.config(core).await?;
    assert_eq!(
        (
            &first["system"],
            &first["latest"][0]["first"],
            &first["changed_at"]
        ),
        (&json!("cisco_ios"), &json!(true), &Value::Null)
    );
    assert!(first["key"]["fingerprint"].is_string(), "{first}");

    // Neither the text nor the database gives a password away.
    let v1 = id(&first["latest"][0]);
    let text = |v: i64| format!("/api/v2/hosts/{core}/config/{v}/text");
    let shown = s.c.ok("GET", &text(v1), None).await?["text"].to_string();
    assert!(
        shown.contains("enable secret 5 ••••••") && !shown.contains("$1$made"),
        "{shown}"
    );
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM device_configs WHERE id = $1")
        .bind(v1)
        .fetch_one(s.db.store.pool())
        .await?;
    assert!(!sealed.windows(8).any(|w| w == b"$1$made$" || w == b"hostname"));

    // The same again is no version.
    s.ask(core).await?;
    assert_eq!(s.config(core).await?["versions"], 1);
    assert_eq!(s.problems(core).await?, []);

    // A change is one, with a notice that is only for the record.
    change(&switch, |d| {
        d.config = d
            .config
            .replace(" description Break room", " description Lobby")
            .replace("community example-ro", "community example-other");
    });
    s.ask(core).await?;
    let now_ = s.config(core).await?;
    let v2 = id(&now_["latest"][0]);
    assert_eq!(
        (
            &now_["versions"],
            &now_["latest"][0]["added"],
            &now_["latest"][0]["removed"]
        ),
        (&json!(2), &json!(2), &json!(2))
    );
    let told = s.problems(core).await?;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (told[0].0.as_str(), told[0].1.as_str()),
        ("Configuration changed", "information")
    );
    assert!(told[0].2.contains("interface GigabitEthernet1/0/7"), "{told:?}");
    s.round(now() + 1_000).await?;
    assert_eq!(s.problems(core).await?, []);

    let diff = |to: i64, from: &str| format!("/api/v2/hosts/{core}/config/{to}/changes{from}");
    let d = s.c.ok("GET", &diff(v2, ""), None).await?;
    assert_eq!((id(&d["from"]), id(&d["to"])), (v1, v2));
    let said = d["hunks"].to_string();
    assert!(
        said.contains("description Lobby") && !said.contains("example-"),
        "{said}"
    );
    let lines: Vec<&Value> = d["hunks"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|h| h["lines"].as_array().into_iter().flatten())
        .filter(|l| l["secret"] == true)
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let back = s.c.ok("GET", &diff(v1, &format!("?from={v2}")), None).await?;
    assert_eq!(id(&back["from"]), v2);
    assert_eq!(s.c.ok("GET", &diff(v1, ""), None).await?["hunks"], json!([]));
    // Not those of another device.
    let r =
        s.c.send("GET", &format!("/api/v2/hosts/{fw}/config/{v1}/text"), None)
            .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let list = s.c.ok("GET", "/api/v2/configs/changes", None).await?;
    assert_eq!(
        (&list["total"], &list["items"][0]["host"]["name"]),
        (&json!(1), &json!("core-sw-01"))
    );

    // With its passwords only after a second step, and never unseen.
    let whole = format!("/api/v2/hosts/{core}/config/{v2}/original");
    let r = s.c.ok("POST", &whole, None).await?;
    assert!(r["text"].as_str().is_some_and(|t| t.contains("example-other")));
    let looked = "SELECT count(*) FROM audit_log WHERE action = 'configuration.secrets_shown'";
    assert_eq!(s.count(looked).await?, 1);
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 hour'")
        .execute(s.db.store.pool())
        .await?;
    let r = s.c.send("POST", &whole, None).await?;
    assert_eq!(r.body["error"]["code"], "mfa_step_up_required", "{}", r.body);
    // Somebody without the permission does not get it at all, but sees the rest.
    sqlx::query("UPDATE sessions SET mfa_at = now()")
        .execute(s.db.store.pool())
        .await?;
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(s.db.store.pool())
        .await?;
    assert_eq!(
        s.c.send("POST", &whole, None).await?.status,
        StatusCode::FORBIDDEN
    );
    let copy = format!("/api/v2/hosts/{core}/config/copy");
    assert_eq!(s.c.send("POST", &copy, None).await?.status, StatusCode::FORBIDDEN);
    assert_eq!(s.c.send("GET", &text(v2), None).await?.status, StatusCode::OK);
    assert_eq!(s.count(looked).await?, 1);
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn nights_without_a_copy_and_another_key() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let key = host_key(false)?;
    let switch = serve_ssh(Cli::cisco(), key).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    s.round(now()).await?;
    assert_eq!(s.config(core).await?["state"], "ok");

    // Refused once by hand, then at night: only nights count.
    change(&switch, |d| d.password = "another".to_owned());
    s.ask(core).await?;
    let c = s.config(core).await?;
    assert_eq!(c["state"], "failing");
    assert!(c["error"].as_str().is_some_and(|e| e.contains("refused")), "{c}");
    for night in 1..=3 {
        assert_eq!(s.problems(core).await?, [], "before night {night}");
        sqlx::query("UPDATE config_copies SET tried_at = now() - interval '1 day'")
            .execute(s.db.store.pool())
            .await?;
        s.round(now()).await?;
        // Once a night.
        s.round(now()).await?;
        let n: i32 = sqlx::query_scalar("SELECT failed_nights FROM config_copies")
            .fetch_one(s.db.store.pool())
            .await?;
        assert_eq!(n, night);
    }
    let told = s.problems(core).await?;
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].0.as_str(), told[0].1.as_str()),
        ("Configuration backup", "warning")
    );
    assert!(told[0].2.starts_with("No copy for 3 nights."), "{told:?}");
    change(&switch, |d| d.password = "example-password".to_owned());
    s.ask(core).await?;
    assert_eq!(s.problems(core).await?, []);

    // Another device at its address gets no password until somebody says so.
    let other = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    s.set(core, "ssh.port", json!(other.addr.port())).await?;
    s.ask(core).await?;
    let c = s.config(core).await?;
    assert_eq!(c["state"], "key_changed", "{c}");
    assert_eq!((other.seen().passwords, s.problems(core).await?.len()), (0, 1));
    let accept = format!("/api/v2/hosts/{core}/config/key");
    let r =
        s.c.send("POST", &accept, Some(json!({"fingerprint": "SHA256:x"})))
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let new = json!({"fingerprint": c["new_key"]["fingerprint"]});
    s.c.ok("POST", &accept, Some(new)).await?;
    s.round(now()).await?;
    let c = s.config(core).await?;
    assert_eq!((&c["state"], &c["new_key"]), (&json!("ok"), &Value::Null));
    assert_eq!(s.problems(core).await?, []);
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action = 'ssh.key_accepted'")
            .await?,
        1
    );

    // Turned off: no more tries, no checks, but the copies stay.
    s.set(core, "config.backup", json!(false)).await?;
    s.round(now() + DAY).await?;
    let c = s.config(core).await?;
    assert_eq!((&c["state"], &c["versions"]), (&json!("off"), &json!(1)));
    let checks = "SELECT count(*) FROM services WHERE kind = 'config'";
    assert_eq!(s.count(checks).await?, 0);
    let copy = format!("/api/v2/hosts/{core}/config/copy");
    assert_eq!(s.c.send("POST", &copy, None).await?.status, StatusCode::CONFLICT);
    Ok(s.db.drop_db().await?)
}

/// A computer that says it is a switch, and that a rule added, gets no password
/// before a person asks for it.
#[tokio::test]
async fn a_host_that_a_rule_added_waits_for_a_person() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let new = s.host("acc-sw-09", "cisco_ios", &switch).await?;
    sqlx::query(
        "INSERT INTO auto_added (rule_name, host_id, host_name, address, added_at)
         VALUES ('Switches', $1, 'acc-sw-09', '10.20.0.9', now())",
    )
    .bind(new)
    .execute(s.db.store.pool())
    .await?;
    s.round(now()).await?;
    s.round(now() + DAY).await?;
    // Not with all the others either.
    let asked = s.c.ok("POST", "/api/v2/configs/copy", None).await?;
    assert_eq!(asked["devices"], 0);
    s.round(now()).await?;
    assert_eq!(switch.seen().passwords, 0);
    assert_eq!(s.config(new).await?["state"], "first_by_hand");

    // It refuses: still no try by itself, on any night.
    change(&switch, |d| d.password = "another".to_owned());
    s.ask(new).await?;
    let sent = switch.seen().passwords;
    assert_eq!((sent, &s.config(new).await?["state"]), (1, &json!("failing")));
    s.round(now() + 2 * DAY).await?;
    assert_eq!(switch.seen().passwords, sent);

    // Once a person's try worked, it is like any other.
    change(&switch, |d| d.password = "example-password".to_owned());
    s.ask(new).await?;
    assert_eq!(s.config(new).await?["state"], "ok");
    let sent = switch.seen().passwords;
    sqlx::query("UPDATE config_copies SET tried_at = now() - interval '1 day'")
        .execute(s.db.store.pool())
        .await?;
    s.round(now()).await?;
    assert!(switch.seen().passwords > sent);
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn rules_that_configurations_must_meet() -> Result<()> {
    const RULES: &str = "/api/v2/configs/rules";
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let annex = serve_ssh(edgeswitch(), host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    s.host("annex-sw-01", "edgeswitch", &annex).await?;
    s.round(now()).await?;

    // The ones to begin with are only shown, and our made-up devices are good.
    let starters = s.c.ok("GET", RULES, None).await?;
    let all = starters.as_array().cloned().unwrap_or_default();
    assert_eq!(all.len(), 10);
    for r in &all {
        assert_eq!((&r["broken"], &r["state"]), (&json!(0), &json!("none")), "{r}");
        // Each of our two devices was looked at.
        let systems = r["systems"].to_string();
        let ours = ["cisco_ios", "edgeswitch"]
            .iter()
            .filter(|o| systems.contains(**o));
        assert_eq!(r["devices"], ours.count(), "{r}");
    }
    let checks = "SELECT count(*) FROM services WHERE name = 'Configuration rules'";
    assert_eq!(s.count(checks).await?, 0);

    // A rule of one's own, for some of them.
    let hosts = json!({"name": "Core", "hosts": [core], "conditions": []});
    let group = id(&s.c.ok("POST", "/api/v2/host-groups", Some(hosts)).await?);
    let mut rule = json!({"name": "No plain HTTPS", "must": false, "lines": ["ip http secure-server"],
                          "systems": ["cisco_ios", "edgeswitch"], "state": "critical", "host_groups": [group]});
    let made = s.c.ok("POST", RULES, Some(rule.clone())).await?;
    assert_eq!(
        (&made["devices"], &made["broken"], &made["host_groups"][0]["name"]),
        (&json!(1), &json!(1), &json!("Core"))
    );
    s.round(now()).await?;
    let told = s.problems(core).await?;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].2, "It breaks: No plain HTTPS.");
    let c = s.config(core).await?;
    let broken = c["results"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["ok"] == false)
        .cloned()
        .unwrap_or_default();
    assert_eq!(broken["found"][0]["text"], "ip http secure-server");
    assert_eq!(c["broken"][0]["name"], "No plain HTTPS");
    let r =
        s.c.send("DELETE", &format!("/api/v2/host-groups/{group}"), None)
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // What is wrong with it is said at the field.
    for (field, value) in [
        ("lines", json!([])),
        ("systems", json!(["junos"])),
        ("name", json!("no telnet (cisco)")),
        ("host_groups", json!([999_999])),
    ] {
        let mut bad = rule.clone();
        bad["name"] = json!("Another");
        bad[field] = value;
        let r = s.c.send("POST", RULES, Some(bad)).await?;
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }

    // The device is put right, then the rule is changed, then it is gone.
    change(&switch, |d| {
        d.config = d
            .config
            .replace("ip http secure-server", "no ip http secure-server")
    });
    s.ask(core).await?;
    let open = s.problems(core).await?;
    assert!(open.iter().all(|p| p.0 != "Configuration rules"), "{open:?}");
    rule["must"] = json!(true);
    rule["state"] = json!("warning");
    let one = format!("{RULES}/{}", id(&made));
    let now_ = s.c.ok("PUT", &one, Some(rule)).await?;
    assert_eq!(now_["broken"], 1);
    s.round(now()).await?;
    assert!(
        s.problems(core)
            .await?
            .iter()
            .any(|p| p.0 == "Configuration rules" && p.1 == "warning")
    );
    s.c.ok("DELETE", &one, None).await?;
    s.round(now()).await?;
    assert_eq!(s.count(checks).await?, 0);
    assert_eq!(
        s.c.send("DELETE", &one, None).await?.status,
        StatusCode::NOT_FOUND
    );
    s.c.ok("DELETE", &format!("/api/v2/host-groups/{group}"), None)
        .await?;
    Ok(s.db.drop_db().await?)
}

/// An EdgeSwitch writes only what is not as it came: no line about Telnet or
/// time is a good one (migration 0182).
#[tokio::test]
async fn an_edgeswitch_leaves_out_what_is_as_it_came() -> Result<()> {
    const TELNET: &str = "No Telnet (EdgeSwitch)";
    const TIME: &str = "Time servers are set (EdgeSwitch)";
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(edgeswitch(), host_key(false)?).await?;
    let host = s.host("annex-sw-01", "edgeswitch", &switch).await?;
    let good = edgeswitch().config;
    assert!(!good.contains("telnet server") && !good.contains("sntp "));
    s.ask(host).await?;
    assert_eq!(s.config(host).await?["rules"], 3);
    assert_eq!(s.broken(host).await?, [""; 0]);

    change(&switch, |d| {
        d.config = good.replace(
            "\nconfigure\n",
            "\nip telnet server enable\nconfigure\nno sntp client mode\n",
        );
    });
    s.ask(host).await?;
    assert_eq!(s.broken(host).await?, [TELNET, TIME]);

    // An install from before, where somebody made one of them a warning and
    // wrote the other one anew.
    let pool = s.db.store.pool().clone();
    sqlx::query(
        "UPDATE config_rules SET must = true, state = 'warning',
                lines = '{\"no ip telnet server enable\"}' WHERE name = $1",
    )
    .bind(TELNET)
    .execute(&pool)
    .await?;
    sqlx::query("UPDATE config_rules SET must = true, lines = '{\"sntp server 10.*\"}' WHERE name = $1")
        .bind(TIME)
        .execute(&pool)
        .await?;
    sqlx::raw_sql(include_str!("../../../migrations/0182_edgeswitch_rules.sql"))
        .execute(&pool)
        .await?;
    let rules: Vec<(bool, Vec<String>, String, i32)> = sqlx::query_as(
        "SELECT must, lines, state, revision FROM config_rules WHERE name LIKE '%(EdgeSwitch)' ORDER BY name",
    )
    .fetch_all(&pool)
    .await?;
    let line = |l: &str| vec![l.to_owned()];
    assert_eq!(
        rules,
        [
            (false, line("ip telnet server enable"), "warning".to_owned(), 3),
            (true, line("sntp server 10.*"), "none".to_owned(), 2),
        ]
    );
    Ok(s.db.drop_db().await?)
}

#[tokio::test]
async fn ping_and_traceroute_from_a_switch() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let device = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let switch = s.host("core-sw-01", "cisco_ios", &device).await?;
    // Works without copies of the configuration.
    s.set(switch, "config.backup", json!(false)).await?;
    let pool = s.db.store.pool().clone();
    sqlx::query(
        "WITH i AS (INSERT INTO interfaces (host_id, if_index, key, name, description)
                    VALUES ($1, 50, 'Vlan50', 'Vlan50', 'Phones') RETURNING id)
         INSERT INTO interface_addresses SELECT $1, '10.20.50.1/24', id, now() FROM i",
    )
    .bind(switch)
    .execute(&pool)
    .await?;
    let plain = json!({"name": "web-01", "folder_id": 1, "address": "10.20.0.5", "check": {"mode": "icmp"}});
    let web = id(&s.c.ok("POST", "/api/v2/hosts", Some(plain)).await?);

    let places = s.c.ok("GET", "/api/v2/tools/places", None).await?;
    assert_eq!(
        places,
        json!([{"host": {"id": switch, "name": "core-sw-01"},
                "addresses": [{"address": "10.20.50.1", "port": "Vlan50", "description": "Phones"}],
                "shared": true}])
    );

    let from = json!({"host": switch, "address": "10.20.50.1"});
    let ping =
        json!({"tool": "ping", "target": "web-01", "options": {"count": 2, "every_ms": 200}, "from": from});
    let done = s.tool(ping).await?;
    let run = &done["run"];
    assert_eq!(run["status"], "done", "{done}");
    assert_eq!(
        run["from"],
        json!({"host_id": switch, "name": "core-sw-01", "address": "10.20.50.1", "own": false})
    );
    assert_eq!(
        (&run["host"]["id"], &run["options"]),
        (&json!(web), &json!({"count": 2}))
    );
    assert_eq!(
        done["found"]["answers"],
        json!([{"n": 1, "ms": 4.0}, {"n": 2, "ms": 4.0}])
    );

    let trace = json!({"tool": "traceroute", "target": "10.20.9.5", "from": {"host": switch}});
    let done = s.tool(trace).await?;
    assert_eq!(done["found"]["reached"], true, "{done}");
    assert_eq!(done["found"]["steps"][1]["addresses"], json!(["10.20.9.5"]));
    assert_eq!(done["run"]["from"]["address"], Value::Null);

    // Its own words are kept, also when they make no sense.
    let said = done["found"]["said"].as_str().unwrap_or_default();
    assert!(
        said.starts_with("acc-sw-01# traceroute 10.20.9.5\n") && said.contains("Tracing the route"),
        "{said}"
    );
    change(&device, |d| d.strange = Some("Echo: fine\nBye".to_owned()));
    for tool in ["ping", "traceroute"] {
        let done = s
            .tool(json!({"tool": tool, "target": "web-01", "from": {"host": switch}}))
            .await?;
        assert_eq!(done["run"]["status"], "failed", "{done}");
        assert_eq!(
            done["run"]["error"],
            "Sentinel cannot read what the device answered."
        );
        assert!(
            done["found"]["said"]
                .as_str()
                .is_some_and(|w| w.ends_with("\nEcho: fine\nBye")),
            "{done}"
        );
    }
    change(&device, |d| d.strange = None);

    // What a device does not do, and what it does not have.
    for (ask, field) in [
        (
            json!({"tool": "mtr", "target": "web-01", "from": {"host": switch}}),
            "from",
        ),
        (
            json!({"tool": "ping", "target": "web-01", "options": {"count": 31}, "from": {"host": switch}}),
            "count",
        ),
        (
            json!({"tool": "ping", "target": "web-01", "from": {"host": web}}),
            "from",
        ),
        (
            json!({"tool": "ping", "target": "web-01", "from": {"host": switch, "address": "10.20.51.1"}}),
            "from",
        ),
        (
            json!({"tool": "ping", "target": "2001:db8::5", "from": {"host": switch}}),
            "target",
        ),
        (
            json!({"tool": "ping", "target": "core-sw-01", "from": {"host": switch}}),
            "target",
        ),
        (
            json!({"tool": "ping", "target": "169.254.169.254", "from": {"host": switch}}),
            "target",
        ),
    ] {
        let r = s.c.send("POST", "/api/v2/tools/runs", Some(ask.clone())).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{ask}: {}", r.body);
        assert!(r.body["error"]["fields"][field].is_string(), "{ask}: {}", r.body);
    }

    // Another key gets no password, here neither.
    drop(device);
    let other = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    s.set(switch, "ssh.port", json!(other.addr.port())).await?;
    let ask = json!({"tool": "ping", "target": "web-01", "from": {"host": switch}});
    let done = s.tool(ask).await?;
    assert_eq!(done["run"]["status"], "failed", "{done}");
    assert!(
        done["run"]["error"].as_str().is_some_and(|e| e.contains("key")),
        "{done}"
    );

    // The name stays when the host goes.
    sqlx::query("DELETE FROM hosts WHERE id = $1")
        .bind(switch)
        .execute(&pool)
        .await?;
    let list = s.c.ok("GET", "/api/v2/tools/runs?q=core-sw", None).await?;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(5), "{list}");
    assert_eq!(list["items"][0]["from"]["host_id"], Value::Null);
    let from: Vec<String> = sqlx::query_scalar(
        "SELECT detail->>'from' FROM audit_log WHERE action = 'tools.ping' AND outcome = 'success'",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(from, ["core-sw-01"; 3]);
    Ok(())
}

const OWN: &str = "/api/v2/own-credentials";

/// Somebody else in the same Sentinel.
async fn another(c: &Client, name: &str, role: i64) -> Result<(i64, Client)> {
    let pw = SecretString::from(PASSWORD);
    let (user, _) = c
        .state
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
    let pool = c.state.store.pool().clone();
    sqlx::query("UPDATE user_roles SET role_id = $1 WHERE user_id = $2")
        .bind(role)
        .bind(user.id)
        .execute(&pool)
        .await?;
    let mut other = Client {
        state: c.state.clone(),
        cookie: String::new(),
    };
    let sign_in = json!({"username": name, "password": PASSWORD});
    other.ok("POST", "/api/v2/auth/sign-in", Some(sign_in)).await?;
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(&pool)
        .await?;
    Ok((user.id, other))
}

fn radius(name: &str) -> Value {
    json!({"name": name, "user": "sentinel", "password": "example-password",
           "enable": true, "enable_password": "example-enable"})
}

/// Sends it without and then with the key that the first answer names.
async fn say_yes(c: &mut Client, path: &str, body: &Value, at: &str) -> Result<Reply> {
    let asked = c.send("POST", path, Some(body.clone())).await?;
    assert_eq!(asked.status, StatusCode::CONFLICT, "{}", asked.body);
    assert_eq!(asked.body["error"]["code"], "unknown_device", "{}", asked.body);
    assert_eq!(asked.body["error"]["fields"]["host"], "core-sw-01");
    let mut yes = body.clone();
    *yes.pointer_mut(at).expect("an object") = asked.body["error"]["fields"]["fingerprint"].clone();
    c.send("POST", path, Some(yes)).await
}

#[tokio::test]
async fn own_credentials_are_for_their_owner_only() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    s.set(core, "config.backup", json!(false)).await?;
    let (ann, mut anns) = another(&s.c, "ann", 1).await?;

    let made = anns.ok("POST", OWN, Some(radius("My RADIUS login"))).await?;
    let mine = id(&made);
    assert_eq!(
        (&made["user"], &made["sign_in"], &made["secrets_set"]),
        (
            &json!("sentinel"),
            &json!("password"),
            &json!(["enable_password", "password"])
        )
    );
    assert!(!made.to_string().contains("example-"), "{made}");
    let twice = anns.send("POST", OWN, Some(radius("my radius LOGIN"))).await?;
    assert!(
        twice.body["error"]["fields"]["name"].is_string(),
        "{}",
        twice.body
    );

    // An administrator neither sees, changes, deletes nor uses it.
    assert_eq!(s.c.ok("GET", OWN, None).await?, json!([]));
    let shared = s.c.ok("GET", "/api/v2/credentials", None).await?;
    assert!(!shared.to_string().contains("RADIUS"), "{shared}");
    let one = format!("{OWN}/{mine}");
    let ping = json!({"tool": "ping", "target": "10.20.9.5",
                      "from": {"host": core, "own_credential": mine, "device_key": null}});
    let test = json!({"host_id": core, "credential_id": mine, "device_key": null});
    let copy = json!({"own_credential": mine});
    s.set(core, "config.backup", json!(true)).await?;
    for (method, path, body) in [
        ("PUT", one.clone(), Some(radius("x"))),
        ("DELETE", one.clone(), None),
        ("POST", format!("{OWN}/test"), Some(test.clone())),
        ("POST", "/api/v2/tools/runs".to_owned(), Some(ping.clone())),
        ("POST", format!("/api/v2/hosts/{core}/config/copy"), Some(copy)),
    ] {
        let r = s.c.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{method} {path}: {}", r.body);
    }
    s.set(core, "config.backup", json!(false)).await?;
    assert_eq!(switch.seen().passwords, 0);

    // The device gets no password before its owner says so, once.
    let done = say_yes(&mut anns, "/api/v2/tools/runs", &ping, "/from/device_key").await?;
    assert_eq!(done.status, StatusCode::CREATED, "{}", done.body);
    let run = id(&done.body);
    let path = format!("/api/v2/tools/runs/{run}");
    let mut now_ = Value::Null;
    // Ten pings from a device take ten seconds, more on a busy machine.
    for _ in 0..800 {
        now_ = anns.ok("GET", &path, None).await?;
        if now_["run"]["status"] != "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(now_["run"]["status"], "done", "{now_}");
    assert_eq!(now_["run"]["from"]["own"], true);
    let tried = anns
        .ok("POST", &format!("{OWN}/test"), Some(test.clone()))
        .await?;
    assert_eq!(
        (&tried["ok"], &tried["name"]),
        (&json!(true), &json!("acc-sw-01"))
    );
    let list = anns.ok("GET", OWN, None).await?;
    assert_eq!(list[0]["last_used"]["host"]["name"], "core-sw-01", "{list}");

    // Somebody else's yes does not count for another person.
    let theirs = id(&s.c.ok("POST", OWN, Some(radius("Mine"))).await?);
    let sent = switch.seen().passwords;
    let ask = json!({"host_id": core, "credential_id": theirs});
    let r = s.c.send("POST", &format!("{OWN}/test"), Some(ask)).await?;
    assert_eq!(r.body["error"]["code"], "unknown_device");
    // A wrong key is no yes.
    let ask = json!({"host_id": core, "credential_id": theirs, "device_key": "SHA256:x"});
    let r = s.c.send("POST", &format!("{OWN}/test"), Some(ask)).await?;
    assert_eq!(r.body["error"]["code"], "unknown_device");
    assert_eq!(switch.seen().passwords, sent);

    // Saying so asks for a fresh second step, and so does making one.
    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 day'")
        .execute(s.db.store.pool())
        .await?;
    let ask = json!({"host_id": core, "credential_id": theirs, "device_key": r.body["error"]["fields"]["fingerprint"]});
    for (path, body) in [(format!("{OWN}/test"), ask), (OWN.to_owned(), radius("Another"))] {
        let r = s.c.send("POST", &path, Some(body)).await?;
        assert_eq!(r.body["error"]["code"], "mfa_step_up_required", "{}", r.body);
    }
    sqlx::query("UPDATE sessions SET mfa_at = now()")
        .execute(s.db.store.pool())
        .await?;

    // The audit log says that, and not which.
    let log: Vec<String> =
        sqlx::query_scalar("SELECT action || ' ' || detail::text FROM audit_log WHERE action LIKE 'own_%'")
            .fetch_all(s.db.store.pool())
            .await?;
    assert!(
        log.iter().any(|l| l.starts_with("own_credential.device ")),
        "{log:?}"
    );
    assert!(log.iter().all(|l| !l.contains("RADIUS")), "{log:?}");

    // Whoever sets another password could sign in as Ann, but finds nothing.
    let new = json!({"password": "another long staple battery"});
    s.c.ok("POST", &format!("/api/v2/users/{ann}/password"), Some(new))
        .await?;
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM user_credentials WHERE user_id = $1)
              + (SELECT count(*) FROM user_devices WHERE user_id = $1)",
    )
    .bind(ann)
    .fetch_one(s.db.store.pool())
    .await?;
    assert_eq!(left, 0);
    s.c.ok("DELETE", &format!("{OWN}/{theirs}"), None).await?;
    Ok(s.db.drop_db().await?)
}

/// An API token of theirs does not reach them.
#[tokio::test]
async fn own_credentials_need_a_person() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    let mine = id(&s.c.ok("POST", OWN, Some(radius("Mine"))).await?);
    let ask = json!({"name": "script", "scope": "admin"});
    let token = s.c.ok("POST", "/api/v2/tokens", Some(ask)).await?;
    let token = token["token"].as_str().unwrap_or_default().to_owned();
    assert!(!token.is_empty());
    for (method, path, body) in [
        ("GET", OWN.to_owned(), None),
        ("POST", OWN.to_owned(), Some(radius("x"))),
        ("DELETE", format!("{OWN}/{mine}"), None),
        (
            "POST",
            format!("{OWN}/test"),
            Some(json!({"host_id": core, "credential_id": mine})),
        ),
        (
            "POST",
            "/api/v2/tools/runs".to_owned(),
            Some(json!({"tool": "ping", "target": "10.20.9.5",
                        "from": {"host": core, "own_credential": mine}})),
        ),
        (
            "POST",
            format!("/api/v2/hosts/{core}/config/copy"),
            Some(json!({"own_credential": mine})),
        ),
    ] {
        let b = Request::builder()
            .method(method)
            .uri(&path)
            .header(header::HOST, "monitor.example.org")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json");
        let mut req = b.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))?;
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(s.c.state.clone()).oneshot(req).await?;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert_eq!(switch.seen().passwords, 0);
    Ok(s.db.drop_db().await?)
}

/// A copy with one's own, on a device for which nothing shared is meant. The
/// nights do not use it.
#[tokio::test]
async fn a_copy_with_ones_own() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    s.c.ok("DELETE", "/api/v2/folders/1/settings/ssh.credentials", None)
        .await?;
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    assert_eq!(s.config(core).await?["state"], "no_sign_in");
    let places = "/api/v2/tools/places";
    assert_eq!(s.c.ok("GET", places, None).await?, json!([]));
    let mine = id(&s.c.ok("POST", OWN, Some(radius("Mine"))).await?);
    assert_eq!(s.c.ok("GET", places, None).await?[0]["shared"], false);
    let ping = json!({"tool": "ping", "target": "10.20.9.5", "from": {"host": core}});
    let r = s.c.send("POST", "/api/v2/tools/runs", Some(ping)).await?;
    assert!(r.body["error"]["fields"]["from"].is_string(), "{}", r.body);

    let copy = format!("/api/v2/hosts/{core}/config/copy");
    assert_eq!(s.c.send("POST", &copy, None).await?.status, StatusCode::CONFLICT);
    let body = json!({"own_credential": mine, "device_key": null});
    let r = say_yes(&mut s.c, &copy, &body, "/device_key").await?;
    assert!(r.status.is_success(), "{}", r.body);
    assert_eq!(s.config(core).await?["state"], "waiting");
    s.round(now()).await?;
    let c = s.config(core).await?;
    assert_eq!(c["versions"], 1, "{c}");
    let sent = switch.seen().passwords;
    assert!(sent > 0);
    // Nobody misses the nights of a device that never had any.
    assert_eq!(s.problems(core).await?, []);

    // Not at night.
    sqlx::query("UPDATE config_copies SET tried_at = now() - interval '1 day'")
        .execute(s.db.store.pool())
        .await?;
    s.round(now()).await?;
    assert_eq!(switch.seen().passwords, sent);

    // Another device there gets nothing, also when the yes is older.
    let other = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    s.set(core, "ssh.port", json!(other.addr.port())).await?;
    let again = json!({"own_credential": mine});
    s.c.ok("POST", &copy, Some(again.clone())).await?;
    s.round(now()).await?;
    assert_eq!(other.seen().passwords, 0);

    // Once somebody accepts its key for Sentinel, the person is asked too.
    let c = s.config(core).await?;
    let new = json!({"fingerprint": c["new_key"]["fingerprint"]});
    s.c.ok("POST", &format!("/api/v2/hosts/{core}/config/key"), Some(new))
        .await?;
    let r = s.c.send("POST", &copy, Some(again)).await?;
    assert_eq!(r.body["error"]["code"], "unknown_device", "{}", r.body);
    assert_eq!(r.body["error"]["fields"]["changed"], "true");
    assert_eq!(other.seen().passwords, 0);
    Ok(s.db.drop_db().await?)
}

/// Somebody asks with their own while a try with a shared one goes on, which
/// the device refuses.
#[tokio::test]
async fn ones_own_waits_for_a_try_that_runs() -> Result<()> {
    let Some(mut s) = Setup::new().await? else {
        return Ok(());
    };
    // The device answers the shared one only after somebody has asked.
    let held = Arc::new(tokio::sync::Mutex::new(()));
    let hold = held.clone().lock_owned().await;
    let device = Cli {
        held: Some(held),
        ..Cli::cisco()
    };
    let switch = serve_ssh(device, host_key(false)?).await?;
    let core = s.host("core-sw-01", "cisco_ios", &switch).await?;
    let mine = id(&s.c.ok("POST", OWN, Some(radius("Mine"))).await?);
    let shared = s.c.ok("GET", "/api/v2/credentials", None).await?;
    let wrong = json!({"name": "config-backup", "kind": "ssh", "user": "sentinel", "password": "another",
                       "enable": false, "folders": [1]});
    s.c.ok(
        "PUT",
        &format!("/api/v2/credentials/{}", id(&shared[0])),
        Some(wrong),
    )
    .await?;
    let mut copier = Copier::new(s.db.store.clone(), s.c.state.settings.key_ring());
    let runs = tokio::spawn(async move { copier.all(now()).await });
    for _ in 0..2000 {
        if s.config(core).await?["state"] == "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(s.config(core).await?["state"], "running");
    let copy = format!("/api/v2/hosts/{core}/config/copy");
    let body = json!({"own_credential": mine, "device_key": null});
    let r = say_yes(&mut s.c, &copy, &body, "/device_key").await?;
    assert!(r.status.is_success(), "{}", r.body);
    assert_eq!(s.config(core).await?["state"], "running");
    drop(hold);
    runs.await??;
    s.round(now()).await?;
    let c = s.config(core).await?;
    assert_eq!(c["versions"], 1, "{c}");

    // A try that was planned before somebody asked does not take its place.
    s.c.ok("POST", &copy, Some(body)).await?;
    let mut conn = s.db.store.pool().acquire().await?;
    let begun = sentinel_store::device_configs::begins(&mut conn, core, None).await?;
    assert!(!begun);
    assert!(sentinel_store::device_configs::begins(&mut conn, core, Some(mine)).await?);
    drop(conn);
    Ok(s.db.drop_db().await?)
}
