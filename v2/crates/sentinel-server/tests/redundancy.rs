//! Internet lines and redundancy of a site (phase 3, F), against a test database (they skip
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
use sentinel_server::ingest::{CheckResult, Judge, Verdict};
use sentinel_server::redundancy;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_state::{HostState, ServiceState};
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

/// Two sites, and a firewall at HQ with the ports wan1 and wan2.
struct Place {
    hq: i64,
    annex: i64,
    fw: i64,
    ports: Vec<i64>,
}

/// From now on the person only works in one site.
async fn limit_to(db: &TestDb, site: i64) -> Result<()> {
    for sql in [
        "WITH r AS (INSERT INTO roles (name) VALUES ('Site admin') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere)
                    SELECT id, '{inventory.edit}', true FROM r)
         UPDATE user_roles SET role_id = (SELECT id FROM r)",
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users",
    ] {
        let q = sqlx::query(sql);
        let q = if sql.contains("$1") { q.bind(site) } else { q };
        q.execute(db.store.pool()).await?;
    }
    Ok(())
}

async fn place(c: &mut Client, db: &TestDb) -> Result<Place> {
    let mut sites = Vec::new();
    for name in ["HQ", "Annex"] {
        let site = json!({"name": name, "parent_id": 1, "site": {}});
        sites.push(
            c.ok("POST", "/api/v2/folders", Some(site)).await?["id"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    let host =
        json!({"name": "fw-hq-01", "folder_id": sites[0], "address": "10.20.0.1", "check": {"mode": "icmp"}});
    let fw = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"]
        .as_i64()
        .unwrap_or(0);
    let ports = sqlx::query_scalar(
        "INSERT INTO interfaces (host_id, key, name, if_index, kind, speed_bps, admin_status, oper_status)
         SELECT $1, n, n, i, 'physical', 1000000000, 'up', 'up' FROM (VALUES ('wan1', 1), ('wan2', 2)) v (n, i) RETURNING id",
    )
    .bind(fw)
    .fetch_all(db.store.pool())
    .await?;
    // SNMP answers.
    sqlx::query(
        "WITH s AS (INSERT INTO services (host_id, name, kind, params)
                    VALUES ($1, 'SNMP answers', 'snmp', '{\"part\": \"answers\"}') RETURNING host_id, name)
         INSERT INTO check_status (host_id, service, state, state_type, output, status, last_check)
         SELECT host_id, name, 'OK', 'hard', '', '{}', now() FROM s",
    )
    .bind(fw)
    .execute(db.store.pool())
    .await?;
    Ok(Place {
        hq: sites[0],
        annex: sites[1],
        fw,
        ports,
    })
}

#[tokio::test]
async fn circuits_say_how_their_port_is() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let url = format!("/api/v2/folders/{}/circuits", p.hq);
    let cable = json!({"name": "Cable", "provider": "Provider B", "reference": "0000-B", "phone": "555-0101",
        "used_for": "backup", "port_id": p.ports[1], "down_bps": 500_000_000, "up_bps": 50_000_000});
    let r = c.send("POST", &url, Some(cable.clone())).await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id = r.body["id"].as_i64().unwrap_or(0);
    let fiber = json!({"name": "Fiber", "used_for": "primary", "port_id": p.ports[0]});
    assert_eq!(
        c.send("POST", &url, Some(fiber)).await?.status,
        StatusCode::CREATED
    );
    c.ok(
        "POST",
        &url,
        Some(json!({"name": "Radio", "used_for": "primary"})),
    )
    .await
    .ok();

    // Traffic, and one port that is down.
    let set = |sql: &'static str| sqlx::query(sql).execute(db.store.pool());
    set(
        "INSERT INTO device_values (host_id, metric, instance, kind, value, at)
         SELECT host_id, m, id::TEXT, 'gauge', v, now() FROM interfaces,
         (VALUES ('port.in', 100000000.0), ('port.out', 25000000.0)) t (m, v)",
    )
    .await?;
    set("UPDATE interfaces SET oper_status = 'down' WHERE name = 'wan1'").await?;
    let all = c.ok("GET", &url, None).await?;
    let short = |all: &Value| -> Vec<Value> {
        let row = |c: &Value| {
            json!([
                c["name"],
                c["state"],
                c["speed_bps"],
                c["in_bps"],
                c["load_pct"],
                c["port"]["host_name"]
            ])
        };
        all.as_array().into_iter().flatten().map(row).collect()
    };
    assert_eq!(
        short(&all),
        [
            json!(["Fiber", "down", 1_000_000_000, null, null, "fw-hq-01"]),
            json!(["Radio", "unknown", null, null, null, null]),
            // 20 % toward the site, 50 % away from it.
            json!(["Cable", "up", 500_000_000, 1e8, 50.0, "fw-hq-01"]),
        ]
    );

    // A VLAN has no speed of its own, whatever it says.
    set("UPDATE interfaces SET kind = 'virtual' WHERE name = 'wan1'").await?;
    let vlan = c.ok("GET", &url, None).await?;
    assert_eq!(
        short(&vlan)[0],
        json!(["Fiber", "down", null, null, null, "fw-hq-01"])
    );
    set("UPDATE interfaces SET kind = 'physical' WHERE name = 'wan1'").await?;

    // Its device does not answer: nobody knows.
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status)
         VALUES ($1, '', 'DOWN', 'hard', '', '{}')",
    )
    .bind(p.fw)
    .execute(db.store.pool())
    .await?;
    let all = c.ok("GET", &url, None).await?;
    assert_eq!(short(&all)[0][1], "unknown");

    // What is not right.
    for (body, field) in [
        (json!({"name": " ", "used_for": "primary"}), "name"),
        (json!({"name": "X", "used_for": "spare"}), "used_for"),
        (
            json!({"name": "X", "used_for": "primary", "up_bps": 5}),
            "down_bps",
        ),
        (
            json!({"name": "X", "used_for": "primary", "port_id": 999}),
            "port_id",
        ),
    ] {
        let r = c.send("POST", &url, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }
    let twice = c
        .send(
            "POST",
            &url,
            Some(json!({"name": "cable", "used_for": "primary"})),
        )
        .await?;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    let folder = c.send("GET", "/api/v2/folders/1/circuits", None).await?;
    assert_eq!(folder.status, StatusCode::CONFLICT, "the top is no site");

    // A person of the Annex sees a link of theirs, but not the device at HQ,
    // and does not lose the port by changing something else.
    let link = json!({"name": "Link to HQ", "used_for": "primary", "port_id": p.ports[1]});
    let annex = format!("/api/v2/folders/{}/circuits", p.annex);
    let made = c.send("POST", &annex, Some(link)).await?.body["id"]
        .as_i64()
        .unwrap_or(0);
    limit_to(&db, p.annex).await?;
    let one = &c.ok("GET", &annex, None).await?[0];
    assert_eq!(
        (&one["port"], &one["port_hidden"]),
        (&Value::Null, &json!(true)),
        "{one}"
    );
    assert_eq!(c.send("GET", &url, None).await?.status, StatusCode::NOT_FOUND);
    let own = format!("/api/v2/circuits/{id}");
    assert_eq!(c.send("DELETE", &own, None).await?.status, StatusCode::NOT_FOUND);
    let link = json!({"name": "Link", "used_for": "primary"});
    let now = c
        .ok("PUT", &format!("/api/v2/circuits/{made}"), Some(link))
        .await?;
    assert_eq!(
        (&now["name"], &now["port_hidden"]),
        (&json!("Link"), &json!(true))
    );
    let elsewhere = json!({"name": "Link", "used_for": "primary", "port_id": p.ports[0]});
    let r = c
        .send("PUT", &format!("/api/v2/circuits/{made}"), Some(elsewhere))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(db.drop_db().await?)
}

/// The open problems: host, check, severity, whether people were told, and
/// what causes it.
async fn open(db: &TestDb) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT concat_ws(' | ', h.name, p.service, p.severity, CASE WHEN p.announced THEN 'told' ELSE 'quiet' END,
                          rh.name || ' ' || r.service)
         FROM problems p JOIN hosts h ON h.id = p.host_id
         LEFT JOIN problems r ON r.id = p.root_id LEFT JOIN hosts rh ON rh.id = r.host_id
         WHERE p.closed_at IS NULL ORDER BY h.name, p.service",
    )
    .fetch_all(db.store.pool())
    .await?)
}

struct World<'a> {
    db: &'a TestDb,
    judge: Judge,
    now: i64,
}

impl World<'_> {
    /// 15 seconds later: the groups are looked at, and who is told.
    async fn pass(&mut self, times: usize) -> Result<()> {
        for _ in 0..times {
            self.now += 15;
            redundancy::tick(&self.db.store, &mut self.judge, self.now).await?;
            sentinel_server::downtime::tick(&self.db.store, self.now - 15, self.now).await?;
        }
        Ok(())
    }

    /// The same result three times, a minute apart in the past.
    async fn say(&mut self, host: i64, service: &str, verdict: Verdict) -> Result<()> {
        for ago in [2, 1, 0] {
            let r = CheckResult {
                host_id: host,
                service: service.to_owned(),
                at: self.now - ago,
                verdict,
                output: "It said so".to_owned(),
                values: Vec::new(),
                passive: false,
            };
            let _ = self.judge.result(&self.db.store, &r).await?;
        }
        Ok(())
    }

    /// A port changes, and the device was asked just now.
    async fn port(&self, name: &str, oper: &str) -> Result<()> {
        sqlx::query("UPDATE interfaces SET oper_status = $2 WHERE name = $1")
            .bind(name)
            .bind(oper)
            .execute(self.db.store.pool())
            .await?;
        sqlx::query("UPDATE check_status SET last_check = to_timestamp($1) WHERE service = 'SNMP answers'")
            .bind(self.now)
            .execute(self.db.store.pool())
            .await?;
        Ok(())
    }
}

#[tokio::test]
async fn one_line_down_is_a_warning_and_all_are_one_problem_for_the_site() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let mut hosts = Vec::new();
    for (name, ip) in [("srv-annex-01", "10.20.8.5"), ("sw-annex-01", "10.20.8.1")] {
        let host = json!({"name": name, "folder_id": p.annex, "address": ip, "check": {"mode": "icmp"}});
        hosts.push(
            c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    sqlx::query(
        "INSERT INTO services (host_id, name, kind, params)
         SELECT host_id, 'Interface ' || name, 'snmp', jsonb_build_object('part', 'port', 'instance', id::TEXT)
         FROM interfaces",
    )
    .execute(db.store.pool())
    .await?;
    let circuits = format!("/api/v2/folders/{}/circuits", p.hq);
    let fiber = json!({"name": "Fiber", "used_for": "primary"});
    let fiber = c.send("POST", &circuits, Some(fiber)).await?.body["id"]
        .as_i64()
        .unwrap_or(0);

    let url = format!("/api/v2/folders/{}/redundancy", p.hq);
    let group = json!({"name": "Link to Annex", "cuts_off": p.annex,
        "one_down": "warning", "on_backup": "warning", "all_down": "disaster",
        "members": [{"kind": "circuit", "id": fiber, "used_for": "primary"},
                    {"kind": "port", "id": p.ports[1], "used_for": "backup"}]});
    let r = c.send("POST", &url, Some(group.clone())).await?;
    assert_eq!(
        r.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the fiber has no port yet"
    );
    let with_port = json!({"name": "Fiber", "used_for": "primary", "port_id": p.ports[0]});
    c.ok("PUT", &format!("/api/v2/circuits/{fiber}"), Some(with_port))
        .await?;
    let alone = json!({"name": "X", "one_down": null, "on_backup": null, "all_down": "high",
        "members": [{"kind": "host", "id": p.fw, "used_for": "primary"}]});
    assert_eq!(
        c.send("POST", &url, Some(alone)).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let r = c.send("POST", &url, Some(group.clone())).await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["state"], "ok", "{:#}", r.body);
    assert_eq!(r.body["members"][1]["name"], "fw-hq-01 wan2");
    let id = r.body["id"].as_i64().unwrap_or(0);
    let check = r.body["service_id"].as_i64().unwrap_or(0);
    let r = c
        .send("DELETE", &format!("/api/v2/services/{check}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "it is the group's");

    let mut w = World {
        db: &db,
        judge: Judge::default(),
        now: sentinel_server::health::now(),
    };
    let up = Verdict::Host(HostState::Up);
    let down = Verdict::Host(HostState::Down);
    for h in [p.fw, hosts[0], hosts[1]] {
        w.say(h, "", up).await?;
    }
    w.pass(1).await?;

    // The fiber breaks: one warning, and the port is its symptom.
    w.now += 60;
    w.say(p.fw, "", up).await?;
    w.port("wan1", "down").await?;
    w.say(p.fw, "Interface wan1", Verdict::Service(ServiceState::Critical))
        .await?;
    w.pass(3).await?;
    assert_eq!(
        open(&db).await?,
        [
            "fw-hq-01 | Interface wan1 | high | quiet | fw-hq-01 Link to Annex",
            "fw-hq-01 | Link to Annex | warning | told",
        ]
    );
    let g = &c.ok("GET", &url, None).await?[0];
    assert_eq!(
        (&g["state"], &g["members"][1]["in_use"]),
        (&json!("on_backup"), &json!(true)),
        "{g:#}"
    );

    // Then the radio too, and a server there is noticed first. It waits
    // until the firewall was asked.
    w.now += 60;
    w.say(hosts[0], "", down).await?;
    w.pass(1).await?;
    let mut conn = db.store.pool().acquire().await?;
    let ask = sentinel_store::redundancy::awaited_devices(&mut conn).await?;
    drop(conn);
    assert_eq!(ask, [p.fw]);
    w.port("wan2", "down").await?;
    w.say(p.fw, "", up).await?;
    w.pass(2).await?;
    w.say(hosts[1], "", down).await?;
    let is = open(&db).await?;
    assert_eq!(
        is,
        [
            "fw-hq-01 | Interface wan1 | high | quiet | fw-hq-01 Link to Annex",
            "fw-hq-01 | Link to Annex | disaster | told",
            "srv-annex-01 |  | high | quiet | fw-hq-01 Link to Annex",
        ]
    );
    let output: String = sqlx::query_scalar("SELECT output FROM problems WHERE service = 'Link to Annex'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(output, "Annex is unreachable: Fiber and fw-hq-01 wan2 are down.");
    let (state, says): (String, String) =
        sqlx::query_as("SELECT state, output FROM check_status WHERE host_id = $1 AND service = ''")
            .bind(hosts[1])
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(
        (state.as_str(), says.as_str()),
        ("UNREACHABLE", "Annex is unreachable. It said so")
    );

    // Everything is back.
    w.now += 60;
    w.port("wan1", "up").await?;
    w.port("wan2", "up").await?;
    w.pass(1).await?;
    w.say(hosts[0], "", up).await?;
    w.say(hosts[1], "", up).await?;
    w.say(p.fw, "Interface wan1", Verdict::Service(ServiceState::Ok))
        .await?;
    assert_eq!(open(&db).await?, [""; 0]);

    // The firewall itself is down: that is the cause, for the links and for
    // the site behind them.
    w.now += 60;
    w.say(p.fw, "", down).await?;
    w.say(hosts[0], "", down).await?;
    w.pass(3).await?;
    assert_eq!(
        open(&db).await?,
        [
            "fw-hq-01 |  | high | told",
            "fw-hq-01 | Link to Annex | disaster | quiet | fw-hq-01 ",
            "srv-annex-01 |  | high | quiet | fw-hq-01 ",
        ]
    );
    w.now += 60;
    for h in [p.fw, hosts[0]] {
        w.say(h, "", up).await?;
    }
    w.port("wan1", "up").await?;
    w.pass(1).await?;
    assert_eq!(open(&db).await?, [""; 0]);

    // The device with the check is deleted: the group goes on without it.
    let extra =
        json!({"name": "sw-hq-01", "folder_id": p.hq, "address": "10.20.0.2", "check": {"mode": "icmp"}});
    let extra = c.ok("POST", "/api/v2/hosts", Some(extra)).await?["id"]
        .as_i64()
        .unwrap_or(0);
    let pair = json!({"name": "Pair", "one_down": "warning", "on_backup": null, "all_down": "high",
        "members": [{"kind": "host", "id": extra, "used_for": "primary"},
                    {"kind": "host", "id": hosts[1], "used_for": "primary"},
                    {"kind": "host", "id": hosts[0], "used_for": "primary"}]});
    c.ok("POST", &url, Some(pair)).await?;
    c.ok("DELETE", &format!("/api/v2/hosts/{extra}"), None).await?;
    w.pass(1).await?;
    let on: i64 = sqlx::query_scalar("SELECT host_id FROM services WHERE name = 'Pair'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(on, hosts[1]);

    // Both links are up, but the traffic goes over the backup.
    let way = "UPDATE interfaces SET default_route = (name = $1)";
    sqlx::query(way).bind("wan2").execute(db.store.pool()).await?;
    w.now += 60;
    w.say(p.fw, "", up).await?;
    w.pass(4).await?;
    assert_eq!(open(&db).await?, ["fw-hq-01 | Link to Annex | warning | told"]);
    let output: String = sqlx::query_scalar(
        "SELECT output FROM problems WHERE service = 'Link to Annex' AND closed_at IS NULL",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(
        output,
        "Running on the backup, fw-hq-01 wan2, though Fiber is up."
    );
    let own = format!("/api/v2/redundancy/{id}");
    let now = c.ok("GET", &own, None).await?;
    assert_eq!(now["state"], "on_backup");
    assert_eq!(now["site_id"], p.hq);
    let used = |v: &Value| -> Vec<Value> {
        let all = v["members"].as_array().into_iter().flatten();
        all.filter(|m| m["in_use"] == true)
            .map(|m| m["name"].clone())
            .collect()
    };
    assert_eq!(used(&now), ["fw-hq-01 wan2"], "and not Fiber, which is up");
    sqlx::query(way).bind("wan1").execute(db.store.pool()).await?;
    w.pass(1).await?;
    assert_eq!(open(&db).await?, [""; 0]);

    // Changed: another name, and nobody hears of one that is down.
    let mut other = group;
    other["name"] = json!("Annex");
    other["on_backup"] = Value::Null;
    let r = c.ok("PUT", &own, Some(other)).await?;
    assert_eq!(r["service_id"], check, "the same check");
    w.port("wan1", "down").await?;
    w.pass(4).await?;
    assert_eq!(open(&db).await?, [""; 0]);
    assert_eq!(c.ok("GET", &url, None).await?[0]["state"], "on_backup");

    c.ok("DELETE", &own, None).await?;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM services WHERE kind = 'group'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(left, 1, "that of the other group");
    Ok(db.drop_db().await?)
}

/// VPN tunnels (phase 4, F6): what the firewalls at both ends say.
#[tokio::test]
async fn tunnels_and_who_is_at_the_other_end() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let url = format!("/api/v2/hosts/{}/tunnels", p.fw);
    assert_eq!(c.ok("GET", &url, None).await?, json!([]));

    let far = json!({"name": "annex-fw-01", "folder_id": p.annex, "address": "10.20.40.1", "check": {"mode": "icmp"}});
    let far = c.ok("POST", "/api/v2/hosts", Some(far)).await?["id"].as_i64();
    for (host, name, here, there) in [
        (Some(p.fw), "to-annex", "198.51.100.2", "203.0.113.20"),
        (far, "to-hq", "203.0.113.20", "198.51.100.2"),
        (Some(p.fw), "partner", "198.51.100.2", "192.0.2.99"),
    ] {
        sqlx::query(
            "INSERT INTO device_values (host_id, metric, instance, kind, text, at)
             SELECT $1, m, $2, 'text', t, now() FROM (VALUES
                 ('tunnel_state', 'Down'), ('tunnel_local', $3), ('tunnel_gateway', $4),
                 ('tunnel_networks', '10.20.40.0/22, 10.20.44.0/24')) v (m, t)",
        )
        .bind(host)
        .bind(name)
        .bind(here)
        .bind(there)
        .execute(db.store.pool())
        .await?;
    }
    sqlx::query(
        "WITH s AS (INSERT INTO series (host_id, service, metric, instance, kind, unit)
                    SELECT $1, '@device', m, 'to-annex', 'gauge', 'bps' FROM unnest(ARRAY['tunnel_in', 'tunnel_out']) m RETURNING id)
         INSERT INTO metrics (series_id, at, value) SELECT id, now() - INTERVAL '1 hour', 500 FROM s",
    )
    .bind(p.fw)
    .execute(db.store.pool())
    .await?;
    let all = c.ok("GET", &url, None).await?;
    let (partner, annex) = (&all[0], &all[1]);
    assert_eq!(
        (&partner["name"], &partner["peer"]),
        (&json!("partner"), &Value::Null)
    );
    assert_eq!(annex["peer"], json!({"id": far, "name": "annex-fw-01"}));
    assert_eq!(annex["networks"], json!(["10.20.40.0/22", "10.20.44.0/24"]));
    assert_eq!(
        (&annex["state"], &annex["service_id"]),
        (&json!("down"), &Value::Null)
    );
    assert_eq!(annex["traffic"][0][1], json!(1000.0));

    // A check of it shows its traffic.
    let check = json!({"name": "VPN tunnel to-annex", "kind": "snmp",
        "params": {"part": "health", "metric": "tunnel_state", "instance": "to-annex"}});
    let id = c
        .ok("POST", &format!("/api/v2/hosts/{}/services", p.fw), Some(check))
        .await?["id"]
        .clone();
    let all = c.ok("GET", &url, None).await?;
    assert_eq!(
        (&all[1]["service_id"], &all[1]["service_state"]),
        (&id, &json!("enabled"))
    );
    let graph = c
        .ok(
            "GET",
            &format!("/api/v2/status/services/{id}/graph?hours=24"),
            None,
        )
        .await?;
    let metrics: Vec<_> = graph["series"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| s["metric"].clone())
        .collect();
    assert_eq!(metrics, [json!("tunnel_in"), json!("tunnel_out")]);

    // Who only works at HQ does not learn who is at the Annex.
    limit_to(&db, p.hq).await?;
    let all = c.ok("GET", &url, None).await?;
    assert_eq!(
        (&all[1]["peer"], &all[1]["gateway"]),
        (&Value::Null, &json!("203.0.113.20"))
    );
    let r = c
        .send(
            "GET",
            &format!("/api/v2/hosts/{}/tunnels", far.unwrap_or_default()),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn the_way_to_an_address_goes_over_a_backup() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let mut w = World {
        db: &db,
        judge: Judge::default(),
        now: sentinel_server::health::now(),
    };
    w.say(p.fw, "", Verdict::Host(HostState::Up)).await?;
    // The router at the other end of each line, and the firewall itself.
    sqlx::query(
        "INSERT INTO arp_stays (host_id, interface_id, address, mac, since)
         SELECT host_id, id, ('192.0.2.' || if_index)::INET, '02:00:00:00:00:01', now() FROM interfaces",
    )
    .execute(db.store.pool())
    .await?;
    let mut conn = db.store.pool().acquire().await?;
    let own = [(p.ports[1], "198.51.100.7/24".parse()?)];
    sentinel_store::address_use::sync_own(&mut conn, p.fw, &own, 1).await?;
    drop(conn);

    let url = format!("/api/v2/folders/{}/redundancy", p.hq);
    let mut group = json!({"name": "Link to Annex", "one_down": "warning", "on_backup": "warning",
        "all_down": "high", "route_to": "10.30.0.300",
        "members": [{"kind": "port", "id": p.ports[0], "used_for": "primary"},
                    {"kind": "port", "id": p.ports[1], "used_for": "backup"}]});
    let r = c.send("POST", &url, Some(group.clone())).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    group["route_to"] = json!(" 10.30.0.10 ");
    let made = c.ok("POST", &url, Some(group.clone())).await?;
    assert_eq!(made["route_to"], "10.30.0.10");
    let id = made["id"].as_i64().unwrap_or(0);
    let one = format!("/api/v2/redundancy/{id}");

    let to = "10.30.0.10";
    let (fiber, radio) = (
        ["192.0.2.1".to_owned()],
        ["10.20.0.9".to_owned(), "192.0.2.2".to_owned()],
    );
    let now = w.now;
    // Another way than before counts when a second trace was made.
    assert!(!redundancy::save_way(&db.store, id, to, Ok(&fiber), false, now).await?);
    assert!(redundancy::save_way(&db.store, id, to, Ok(&fiber), true, now).await?);
    w.pass(3).await?;
    let g = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&g["state"], &g["members"][0]["on_route"]),
        (&json!("ok"), &json!(true)),
        "{g:#}"
    );
    assert_eq!(open(&db).await?, Vec::<String>::new());

    // Both lines are up, and the traffic goes over the radio.
    assert!(redundancy::save_way(&db.store, id, to, Ok(&radio), true, now).await?);
    w.pass(3).await?;
    let g = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&g["state"], &g["members"][1]["in_use"]),
        (&json!("on_backup"), &json!(true)),
        "{g:#}"
    );
    assert_eq!(open(&db).await?, ["fw-hq-01 | Link to Annex | warning | told"]);

    // Its own address on the port says the same as its neighbor's.
    let own = ["198.51.100.7".to_owned()];
    assert!(redundancy::save_way(&db.store, id, to, Ok(&own), false, now).await?);
    // Over both, it is not on the backup.
    let both = [fiber.clone(), own.clone()].concat();
    assert!(redundancy::save_way(&db.store, id, to, Ok(&both), true, now).await?);
    w.pass(3).await?;
    assert_eq!(c.ok("GET", &one, None).await?["state"], "ok");
    assert_eq!(open(&db).await?, Vec::<String>::new());

    // A trace that failed says nothing, and what is old says nothing either.
    assert!(redundancy::save_way(&db.store, id, to, Err("No route"), false, now).await?);
    let g = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&g["route_error"], &g["members"][1]["on_route"]),
        (&json!("No route"), &json!(false))
    );
    assert!(redundancy::save_way(&db.store, id, to, Ok(&radio), true, now - 700).await?);
    w.pass(1).await?;
    assert_eq!(c.ok("GET", &one, None).await?["state"], "ok");

    // What was traced for another address is not kept.
    group["route_to"] = json!("10.30.0.11");
    c.ok("PUT", &one, Some(group)).await?;
    assert!(redundancy::save_way(&db.store, id, to, Ok(&radio), true, now).await?);
    let g = c.ok("GET", &one, None).await?;
    assert_eq!(
        (&g["route_at"], &g["members"][1]["on_route"]),
        (&Value::Null, &json!(false))
    );
    Ok(db.drop_db().await?)
}
