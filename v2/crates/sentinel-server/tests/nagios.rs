//! HTTP tests for the Nagios import (phase 2, G1), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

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
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

#[derive(Debug)]
struct Reply {
    status: StatusCode,
    body: Value,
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

/// A small setup, as people write it.
const CONFIG: &str = r"
define command {
    command_name check-host-alive
    command_line $USER1$/check_ping -H $HOSTADDRESS$ -w 3000.0,80% -c 5000.0,100% -p 5
}
define command {
    command_name check_http
    command_line $USER1$/check_http -I $HOSTADDRESS$ $ARG1$
}
define command {
    command_name check_nrpe
    command_line $USER1$/check_nrpe -H $HOSTADDRESS$ -c $ARG1$
}
define command {
    command_name check_ssh
    command_line $USER1$/check_ssh $HOSTADDRESS$
}
define command {
    command_name check_snmp
    command_line $USER1$/check_snmp -H $HOSTADDRESS$ -C hunter2 $ARG1$
}
define host {
    name                  base
    register              0
    check_command         check-host-alive
    check_interval        5
    retry_interval        1
    max_check_attempts    10
}
define host {
    use                   base
    host_name             core-sw-01
    alias                 The switch in the server room
    address               10.20.0.2
    hostgroups            network
}
define host {
    use                   base
    host_name             web-01
    address               10.20.1.5
    parents               core-sw-01
    hostgroups            servers
    notifications_enabled 0
}
define host {
    use                   base
    host_name             file-01
    address               files.example.org
    parents               core-sw-01
    hostgroups            servers
}
define host {
    use                   base
    host_name             localhost
    address               127.0.0.1
    hostgroups            servers
}
define hostgroup {
    hostgroup_name        servers
    alias                 Servers of all kinds
}
define hostgroup {
    hostgroup_name        network
}
define service {
    host_name             web-01
    service_description   HTTP
    check_command         check_http!-S -a sam:hunter2
}
define service {
    host_name             web-01,file-01,localhost
    service_description   SSH
    check_command         check_ssh
}
define service {
    hostgroup_name        servers
    service_description   Load
    check_command         check_nrpe!check_load
}
define service {
    host_name             core-sw-01
    service_description   Up for
    check_command         check_snmp!-o sysUpTime.0 -w 30000:
}
define servicedependency {
    host_name                      web-01
    service_description            SSH
    dependent_service_description  HTTP
}
define contact {
    contact_name          sam
    email                 sam@example.org
}
define contact {
    contact_name          noc
}
define contactgroup {
    contactgroup_name     network-team
    members               sam,noc
}
define timeperiod {
    timeperiod_name       24x7
    sunday                00:00-24:00
    monday                00:00-24:00
    tuesday               00:00-24:00
    wednesday             00:00-24:00
    thursday              00:00-24:00
    friday                00:00-24:00
    saturday              00:00-24:00
}
define timeperiod {
    timeperiod_name       workdays
    monday                08:00-17:00
    tuesday               08:00-17:00
    december 25           00:00-00:00
}
";

fn request(text: &str, choices: Value) -> Value {
    json!({"files": [{"name": "objects.cfg", "text": text}], "choices": choices})
}

/// Looks, then does what was looked at.
async fn bring(c: &mut Client, mut body: Value) -> Result<Reply> {
    let seen = c
        .send("POST", "/api/v2/nagios/preview", Some(body.clone()))
        .await?;
    assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
    body["preview_id"] = seen.body["preview_id"].clone();
    c.send("POST", "/api/v2/nagios/import", Some(body)).await
}

fn named<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array()
        .and_then(|l| l.iter().find(|x| x["name"] == name))
        .unwrap_or(&Value::Null)
}

#[tokio::test]
async fn a_setup_comes_over() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (noc, mut c) = admin(&state).await?;
    let folder = |name: &str| json!({"parent_id": 1, "name": name, "site": {}});
    let hq = c.id("POST", "/api/v2/folders", folder("HQ")).await?;
    let annex = c.id("POST", "/api/v2/folders", folder("Annex")).await?;
    let choices = json!({"folder_id": hq, "folders": {"network": annex}, "intervals": true});

    let r = c
        .send(
            "POST",
            "/api/v2/nagios/preview",
            Some(request(CONFIG, choices.clone())),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let text = r.body.to_string();
    assert!(!text.contains("hunter2"), "a password is shown");
    assert_eq!(
        r.body["counts"],
        json!({"hosts_new": 3, "hosts_existing": 0, "hosts_out": 1, "services_new": 4,
               "services_existing": 0, "services_waiting": 2, "services_out": 2})
    );
    let web = named(&r.body["hosts"], "web-01");
    assert_eq!(web["parents"], json!(["core-sw-01"]));
    assert_eq!(
        named(&web["services"], "HTTP")["depends_on"],
        json!(["web-01 / SSH"])
    );
    assert_eq!(named(&web["services"], "Load")["waits_for"], "agent");
    assert_eq!(named(&r.body["time_periods"], "24x7")["outcome"], "existing");
    assert_eq!(
        named(&r.body["user_groups"], "network-team")["missing"],
        json!(["sam"])
    );
    let hosts = c.send("GET", "/api/v2/hosts", None).await?;
    assert_eq!(
        hosts.body.as_array().map(Vec::len),
        Some(0),
        "looking changed something"
    );

    let done = bring(&mut c, request(CONFIG, choices.clone())).await?;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body["applied"], true);

    let hosts = c.send("GET", "/api/v2/hosts", None).await?.body;
    let (switch, web) = (named(&hosts, "core-sw-01"), named(&hosts, "web-01"));
    assert_eq!(switch["folder_id"], annex);
    assert_eq!(switch["notes"], "The switch in the server room");
    assert_eq!(web["folder_id"], hq);
    assert_eq!(named(&hosts, "file-01")["dns_name"], "files.example.org");
    let id = web["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let services = c
        .send("GET", &format!("/api/v2/hosts/{id}/services"), None)
        .await?
        .body;
    let http = named(&services, "HTTP");
    assert_eq!(http["params"]["url"], "https://10.20.1.5/");
    assert!(!services.to_string().contains("hunter2"));
    let at = switch["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let values = c
        .send("GET", &format!("/api/v2/hosts/{at}/services"), None)
        .await?
        .body;
    assert_eq!(
        named(&values, "Up for")["params"],
        json!({"part": "value", "oid": "1.3.6.1.2.1.1.3.0", "warn_low": 29_999.0})
    );
    assert_eq!(
        named(&values, "SNMP answers")["kind"],
        "snmp",
        "it comes with the first"
    );
    let one = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql).fetch_one(state.store.pool());
    assert_eq!(one("SELECT count(*) FROM host_parents").await?, 2);
    assert_eq!(one("SELECT count(*) FROM service_dependencies").await?, 1);
    assert_eq!(one("SELECT count(*) FROM hosts WHERE NOT alerts").await?, 1);
    assert_eq!(one("SELECT count(*) FROM host_settings").await?, 9);
    assert_eq!(one("SELECT count(*) FROM nagios_links").await?, 7);
    assert_eq!(
        one("SELECT count(*) FROM time_periods WHERE name = 'workdays'").await?,
        1
    );
    assert_eq!(one("SELECT user_id FROM user_group_members").await?, noc);
    assert_eq!(one("SELECT count(*) FROM host_groups").await?, 2);
    let log = one("SELECT count(*) FROM audit_log WHERE action = 'hosts.nagios_import'").await?;
    assert_eq!(log, 1);

    // Again: all of it is there.
    let again = bring(&mut c, request(CONFIG, choices)).await?;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["counts"]["hosts_new"], 0);
    assert_eq!(again.body["counts"]["services_new"], 0);
    assert_eq!(again.body["counts"]["hosts_existing"], 3);
    assert_eq!(one("SELECT count(*) FROM nagios_links").await?, 7);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn only_what_was_looked_at() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut c) = admin(&state).await?;
    let choices = json!({"folder_id": 1});
    let mut body = request(CONFIG, choices);
    let seen = c
        .send("POST", "/api/v2/nagios/preview", Some(body.clone()))
        .await?;
    body["preview_id"] = seen.body["preview_id"].clone();
    // Someone adds one of the hosts in between, by its address.
    let there = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": 1, "name": "The web server", "address": "10.20.1.5"}),
        )
        .await?;
    let r = c
        .send("POST", "/api/v2/nagios/import", Some(body.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM hosts")
        .fetch_one(state.store.pool())
        .await?;
    assert_eq!(n, 1);
    let r = bring(&mut c, body.clone()).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let web = named(&r.body["hosts"], "web-01");
    assert_eq!(
        (&web["outcome"], &web["host_id"]),
        (&json!("existing"), &json!(there))
    );
    // It gets the checks it lacks.
    assert_eq!(named(&web["services"], "SSH")["outcome"], "new");

    body["choices"]["folder_id"] = json!(999);
    let r = c.send("POST", "/api/v2/nagios/preview", Some(body)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    account(&state, "viewer").await?;
    let mut v = sign_in(&state, "viewer").await?;
    let r = v
        .send(
            "POST",
            "/api/v2/nagios/preview",
            Some(request(CONFIG, json!({"folder_id": 1}))),
        )
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(db.drop_db().await?)
}

/// Everyone who changes something holds its lock, then waits for the audit
/// log's. An import holds the audit log's for long, so it must have the
/// others by then.
#[tokio::test]
async fn beside_someone_who_changes_parents() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut c) = admin(&state).await?;
    let mut other = state.store.pool().begin().await?;
    sentinel_store::host_parents::lock(&mut other).await?;
    let import = tokio::spawn(async move { bring(&mut c, request(CONFIG, json!({"folder_id": 1}))).await });
    db.someone_waits_for_a_lock().await?;
    let done = AuditEvent {
        action: "hosts.update",
        outcome: Outcome::Success,
        target: None,
        detail: json!({}),
    };
    audit::audit(&mut other, &Actor::system("test"), &Origin::default(), &done).await?;
    other.commit().await?;
    let r = import.await??;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn the_log_beside_sentinels_problems() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut c) = admin(&state).await?;
    let done = bring(&mut c, request(CONFIG, json!({"folder_id": 1}))).await?;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let web = named(&done.body["hosts"], "web-01")["host_id"].clone();
    // A renamed host is still the one Nagios means.
    let run = |sql: &'static str| sqlx::query(sql).execute(state.store.pool());
    run("UPDATE hosts SET name = 'The web server', created_at = to_timestamp(0) WHERE name = 'web-01'")
        .await?;
    run("UPDATE services SET created_at = to_timestamp(0)").await?;
    run("INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at, announced)
         SELECT id, s, 'high', 'no answer', to_timestamp(f), to_timestamp(f), to_timestamp(f + 600), true
         FROM hosts, (VALUES ('SSH', 1766530000), ('', 1766540000)) v(s, f) WHERE name = 'The web server'")
    .await?;
    let mut log = String::from("[1766520000] Nagios 4.4.6 starting... (PID=1)\n");
    for hour in 0..10 {
        log += &format!(
            "[{}] Auto-save of retention data completed successfully.\n",
            1_766_520_000 + hour * 3_600
        );
    }
    log += "[1766530100] SERVICE ALERT: web-01;SSH;CRITICAL;HARD;3;refused\n\
            [1766530650] SERVICE ALERT: web-01;SSH;OK;HARD;3;fine\n\
            [1766535000] SERVICE ALERT: web-01;HTTP;WARNING;HARD;3;slow\n\
            [1766535300] SERVICE ALERT: web-01;HTTP;OK;HARD;3;fine\n\
            [1766535300] CURRENT HOST STATE: web-01;UP;HARD;1;PING OK\n\
            [1766535300] SERVICE ALERT: web-01;Load;WARNING;HARD;3;9.1\n";
    let body = json!({"files": [{"name": "nagios.log", "text": log}]});
    let r = c
        .send("POST", "/api/v2/nagios/compare", Some(body.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v = &r.body;
    assert_eq!(
        (&v["compared"], &v["both"], &v["only_nagios"], &v["only_sentinel"]),
        (&json!(3), &json!(1), &json!(1), &json!(1)),
        "{v}"
    );
    let rows = v["rows"].as_array().ok_or_else(|| anyhow!("no rows"))?;
    assert_eq!(rows[0]["found_by"], "sentinel");
    assert_eq!((&rows[0]["service"], &rows[0]["host_id"]), (&Value::Null, &web));
    assert_eq!(
        (&rows[1]["service"], &rows[1]["found_by"]),
        (&json!("HTTP"), &json!("nagios"))
    );
    assert_eq!(rows[2]["host"], "The web server");
    assert_eq!(
        v["missing"],
        json!([{"host": "web-01", "service": "Load", "outages": 1}])
    );

    account(&state, "viewer").await?;
    let mut viewer = sign_in(&state, "viewer").await?;
    let r = viewer.send("POST", "/api/v2/nagios/compare", Some(body)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(db.drop_db().await?)
}

/// Hundreds of hosts with thousands of checks, more than the usual size of
/// a request.
#[tokio::test]
async fn a_large_setup() -> Result<()> {
    use std::fmt::Write as _;

    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut c) = admin(&state).await?;
    let mut text = String::from(
        "define command {\n command_name tcp\n command_line /x/check_tcp -H $HOSTADDRESS$ -p $ARG1$\n}\n",
    );
    for h in 0..500 {
        writeln!(
            text,
            "define host {{\n host_name h{h}\n address 10.20.{}.{}\n {}\n}}",
            h / 200,
            h % 200 + 1,
            if h == 0 {
                String::new()
            } else {
                format!("parents h{}", h / 10)
            }
        )?;
    }
    for s in 0..6 {
        writeln!(
            text,
            "define service {{\n host_name *\n service_description Port {s}\n check_command tcp!{}\n}}",
            1000 + s
        )?;
    }
    writeln!(text, "# {}", "x".repeat(2 << 20))?;
    let start = std::time::Instant::now();
    let r = bring(&mut c, request(&text, json!({"folder_id": 1}))).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body["error"]);
    assert_eq!(r.body["counts"]["hosts_new"], 500);
    assert_eq!(r.body["counts"]["services_new"], 3000);
    println!("500 hosts, 3,000 services: {:?}", start.elapsed());
    Ok(db.drop_db().await?)
}
