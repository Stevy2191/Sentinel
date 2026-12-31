//! The network map of a folder (phase 4, C5), against a test database (they
//! skip without one; see `scripts/test-db.sh`).

#![allow(clippy::unwrap_used)]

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
use sentinel_store::links_between::{self, Basis, End, Link};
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

const T0: i64 = 1_800_000_000;

/// A small campus: a firewall, a core, four switches in two sites, an access
/// point and a server, and a switch of another office.
struct Campus {
    all: i64,
    main: i64,
    annex: i64,
    hosts: Vec<i64>,
}

const FW: usize = 0;
const CORE: usize = 1;
const SW1: usize = 2;
const SW2: usize = 3;
const ANNEX: usize = 4;

async fn campus(c: &mut Client) -> Result<Campus> {
    async fn folder(c: &mut Client, parent: i64, name: &str, site: bool) -> Result<i64> {
        let mut body = json!({"parent_id": parent, "name": name});
        if site {
            body["site"] = json!({});
        }
        let v = c.ok("POST", "/api/v2/folders", Some(body)).await?;
        Ok(v["id"].as_i64().unwrap())
    }
    let all = folder(c, 1, "Campus", false).await?;
    let main = folder(c, all, "Main", true).await?;
    let annex = folder(c, all, "Annex", true).await?;
    let far = folder(c, 1, "Far office", true).await?;
    let pool = c.state.store.pool().clone();
    let mut hosts = Vec::new();
    for (i, (name, site, role)) in [
        ("fw-01", main, "firewall"),
        ("core-sw-01", main, "core"),
        ("sw-01", main, "access"),
        ("sw-02", main, "access"),
        ("annex-sw-01", annex, "distribution"),
        ("annex-sw-02", annex, "access"),
        ("ap-01", main, "wireless_ap"),
        ("srv-01", main, "server"),
        ("far-sw-01", far, "core"),
        ("printer-01", main, "printer"),
    ]
    .into_iter()
    .enumerate()
    {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO hosts (folder_id, kind, name, address, check_mode)
             VALUES ($1, 'device', $2, ('10.20.0.' || $3)::INET, 'none') RETURNING id",
        )
        .bind(site)
        .bind(name)
        .bind(i as i32 + 1)
        .fetch_one(&pool)
        .await?;
        sqlx::query(
            "INSERT INTO host_tags (host_id, group_id, choice_id, source)
             SELECT $1, group_id, c.id, 'manual' FROM tag_choices c JOIN tag_groups g ON g.id = group_id
             WHERE g.built_in = 'role' AND c.built_in = $2
             ON CONFLICT (host_id, group_id) DO UPDATE SET choice_id = EXCLUDED.choice_id",
        )
        .bind(id)
        .bind(role)
        .execute(&pool)
        .await?;
        hosts.push(id);
    }
    let out = Campus {
        all,
        main,
        annex,
        hosts,
    };
    for (a, b) in [(0, 1), (1, 2), (1, 3), (1, 4), (4, 5), (2, 6), (1, 7), (1, 8)] {
        connect(c, out.hosts[a], out.hosts[b]).await?;
    }
    Ok(out)
}

/// A port on each, and a cable between them. The ids of the ports.
async fn connect(c: &Client, a: i64, b: i64) -> Result<(i64, i64)> {
    let mut conn = c.state.store.pool().acquire().await?;
    let mut ports = Vec::new();
    for (host, to) in [(a, b), (b, a)] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO interfaces (host_id, key, name, if_index, kind, admin_status, oper_status, speed_bps,
                                     description)
             VALUES ($1, 'to' || $2, 'to' || $2, $2, 'physical', 'up', 'up', 1000000000, 'cable') RETURNING id",
        )
        .bind(host)
        .bind(to)
        .fetch_one(&mut *conn)
        .await?;
        ports.push(id);
    }
    let end = |h, p| End {
        host_id: h,
        port_id: Some(p),
        bundle_id: None,
    };
    let link = Link {
        id: 0,
        a: end(a, ports[0]),
        b: end(b, ports[1]),
        basis: Basis::BothEnds,
        sources: vec!["lldp".to_owned()],
        by_person: false,
        hidden: false,
        first_seen: T0,
        last_seen: Some(T0),
        unseen_since: None,
        faded: false,
    };
    links_between::save(&mut conn, &link).await?;
    Ok((ports[0], ports[1]))
}

fn ids(v: &Value) -> Vec<i64> {
    v["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_i64().unwrap())
        .collect()
}

fn device(v: &Value, id: i64) -> &Value {
    v["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id)
        .unwrap()
}

/// The links of a map as "host-host".
fn cables(v: &Value) -> Vec<(Option<i64>, Option<i64>)> {
    let mut out: Vec<_> = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["a"]["host_id"].as_i64(), l["b"]["host_id"].as_i64()))
        .collect();
    out.sort_unstable();
    out
}

#[tokio::test]
async fn a_map_shows_the_network_of_a_folder() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();

    // The folder of both sites, each site, and the highest one.
    let list = c.ok("GET", "/api/v2/maps", None).await?;
    let names: Vec<(&str, i64)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap(), f["devices"].as_i64().unwrap()))
        .collect();
    assert_eq!(names.len(), 5, "{list}");
    for n in [("Campus", 6), ("Main", 4), ("Annex", 2), ("Far office", 1)] {
        assert!(names.contains(&n), "{names:?}");
    }

    let path = format!("/api/v2/maps/{}", m.all);
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(ids(&v), h[..6]);
    assert_eq!(v["sites"].as_array().unwrap().len(), 2);
    assert_eq!(v["drawing"]["plain"], false);
    assert_eq!(v["can_edit"], true);
    // The far office is a box with its name, and nothing of what is in it.
    let elsewhere = cables(&v);
    assert!(elsewhere.contains(&(None, Some(h[CORE]))) || elsewhere.contains(&(Some(h[CORE]), None)));
    assert_eq!(v["neighbors"][0]["name"], "Far office", "{}", v["neighbors"]);
    let far = v["neighbors"][0]["id"].as_i64().unwrap();
    let boxes = v["drawing"]["nodes"].as_array().unwrap();
    assert!(boxes.iter().any(|n| n["devices"] == json!([-1000 - far])));
    let leads = |l: &Value| {
        [&l["a"], &l["b"]]
            .iter()
            .any(|e| e["site_id"] == far && e["host_id"].is_null())
    };
    assert_eq!(
        v["links"].as_array().unwrap().iter().filter(|l| leads(l)).count(),
        1
    );
    assert!(!v.to_string().contains("far-sw-01"));
    // What is not shown is counted.
    assert_eq!(device(&v, h[SW1])["access_points"], 1);
    assert_eq!(device(&v, h[CORE])["servers"], 1);
    assert_eq!(device(&v, h[FW])["kind"], "firewall");

    // Nothing changed: the same drawing, not another one.
    let again = c.ok("GET", &path, None).await?;
    assert_eq!(
        (&again["drawing"], &again["version"]),
        (&v["drawing"], &v["version"])
    );

    let v = c
        .ok("GET", &format!("{path}?access_points=true&servers=true"), None)
        .await?;
    assert_eq!(ids(&v), h[..8]);
    assert_eq!(device(&v, h[6])["kind"], "access_point");
    assert_eq!(device(&v, h[CORE])["servers"], 0);
    assert_eq!(device(&v, h[7])["kind"], "server");

    // A hypervisor shows with the servers, as what it is.
    sqlx::query(
        "UPDATE host_tags SET choice_id = (SELECT id FROM tag_choices WHERE group_id = 1 AND built_in = 'hypervisor')
         WHERE host_id = $1 AND group_id = 1",
    )
    .bind(h[7])
    .execute(c.state.store.pool())
    .await?;
    let v = c.ok("GET", &path, None).await?;
    let core = device(&v, h[CORE]);
    assert_eq!((&core["servers"], &core["hypervisors"]), (&json!(0), &json!(1)));
    let v = c.ok("GET", &format!("{path}?servers=true"), None).await?;
    assert_eq!(device(&v, h[7])["kind"], "hypervisor");
    assert_eq!(device(&v, h[CORE])["hypervisors"], 0);

    let v = c.ok("GET", &format!("{path}?access=false"), None).await?;
    assert_eq!(ids(&v), [h[FW], h[CORE], h[ANNEX]]);
    let r = c.send("GET", &format!("{path}?fold=5"), None).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c.send("GET", "/api/v2/maps/999999", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

/// A NAS that was added as a network device is no switch.
/// The frames of a drawing: what each stands for.
fn frames(v: &Value) -> Vec<Option<i64>> {
    let all = v["drawing"]["frames"].as_array().unwrap();
    let mut out: Vec<_> = all.iter().map(|f| f["site"].as_i64()).collect();
    out.sort_unstable();
    out
}

#[tokio::test]
async fn a_map_by_role_by_vlan_and_of_what_routes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = c.state.store.pool().clone();
    // The firewall and the core route between VLAN 10 and 20; the ports of
    // the core share one MAC address. An access switch knows its gateway.
    let mut ports = Vec::new();
    for (host, name, mac) in [
        (h[FW], "vlan10", "02:00:00:00:01:10"),
        (h[FW], "vlan99", "02:00:00:00:01:99"),
        (h[CORE], "Vlan10", "02:00:00:00:02:00"),
        (h[CORE], "Vlan20", "02:00:00:00:02:00"),
        (h[SW1], "vlan10", "02:00:00:00:03:00"),
    ] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO interfaces (host_id, key, name, if_index, kind, admin_status, oper_status, mac)
             VALUES ($1, $2, $2, $4, 'virtual', 'up', 'up', $3::MACADDR) RETURNING id",
        )
        .bind(host)
        .bind(name)
        .bind(mac)
        .bind(9000 + ports.len() as i64)
        .fetch_one(&pool)
        .await?;
        ports.push(id);
    }
    for (host, port, address, mac) in [
        (h[FW], ports[0], "10.20.0.2", "02:00:00:00:02:00"),
        (h[FW], ports[0], "10.20.0.3", "02:00:00:00:03:00"),
        (h[FW], ports[1], "10.99.0.7", "02:00:00:00:99:07"),
        (h[CORE], ports[2], "10.20.0.1", "02:00:00:00:01:10"),
        (h[CORE], ports[3], "10.20.0.4", "02:00:00:00:04:00"),
        (h[SW1], ports[4], "10.20.0.1", "02:00:00:00:01:10"),
    ] {
        sqlx::query(
            "INSERT INTO arp_stays (host_id, interface_id, address, mac, since)
             VALUES ($1, $2, $3::INET, $4::MACADDR, now())",
        )
        .bind(host)
        .bind(port)
        .bind(address)
        .bind(mac)
        .execute(&pool)
        .await?;
    }
    for (vlan, mac) in [
        (10, "02:00:00:00:02:00"),
        (10, "02:00:00:00:03:00"),
        (20, "02:00:00:00:04:00"),
    ] {
        sqlx::query(
            "INSERT INTO mac_stays (host_id, interface_id, vlan, mac, since)
             VALUES ($1, $2, $3, $4::MACADDR, now())",
        )
        .bind(h[FW])
        .bind(ports[0])
        .bind(vlan)
        .bind(mac)
        .execute(&pool)
        .await?;
    }

    let path = format!("/api/v2/maps/{}", m.all);
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(frames(&v), [Some(m.main), Some(m.annex)]);
    assert_eq!(device(&v, h[SW1])["vlan"], Value::Null);

    // By role: the same devices and cables, in no site.
    let role = c.ok("GET", &format!("{path}?group=role"), None).await?;
    assert_eq!((ids(&role), cables(&role)), (ids(&v), cables(&v)));
    assert_eq!(frames(&role), []);
    let rows = role["drawing"]["captions"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["caption"]["tier"] == "access"), "{rows:?}");
    assert_eq!(role["sites"].as_array().unwrap().len(), 2);

    // By VLAN: that of the address, and a frame for those not seen in one.
    let vlan = c.ok("GET", &format!("{path}?group=vlan"), None).await?;
    assert_eq!(frames(&vlan), [None, Some(10), Some(20)]);
    assert_eq!(device(&vlan, h[CORE])["vlan"], 10);
    assert_eq!(device(&vlan, h[SW2])["vlan"], 20);
    assert_eq!(device(&vlan, h[ANNEX])["vlan"], Value::Null);
    assert_eq!(vlan["drawing"]["plain"], false);

    // Layer 3: an access switch with one network does not route.
    let routing = c.ok("GET", &format!("{path}?routing=true"), None).await?;
    assert_eq!(ids(&routing), [h[FW], h[CORE]]);
    assert_eq!(cables(&routing), [(Some(h[FW]), Some(h[CORE]))]);
    let link = &routing["links"][0];
    assert_eq!(
        (&link["a"]["port"], &link["b"]["port"]),
        (&json!("vlan10"), &json!("Vlan10"))
    );
    assert_eq!(
        (&link["basis"], &link["sources"]),
        (&json!("both_ends"), &json!(["arp"]))
    );
    let again = c.ok("GET", &format!("{path}?routing=true"), None).await?;
    assert_eq!(again["version"], routing["version"]);
    // A VLAN has no speed of its own, whatever it says: the cable has.
    sqlx::query("UPDATE interfaces SET kind = 'virtual', speed_bps = 10000000 WHERE name ILIKE 'vlan10'")
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO device_values (host_id, metric, instance, kind, value, at)
         SELECT host_id, m, id::TEXT, 'gauge', 50000000, now() FROM interfaces, unnest(ARRAY['port.in', 'port.out']) m
         WHERE name = 'vlan10'",
    )
    .execute(&pool)
    .await?;
    let busy = c.ok("GET", &format!("{path}?routing=true"), None).await?;
    let link = &busy["links"][0];
    let cable =
        &v["links"].as_array().unwrap().iter().find(|l| {
            (l["a"]["host_id"].as_i64(), l["b"]["host_id"].as_i64()) == (Some(h[FW]), Some(h[CORE]))
        });
    let speed = cable.and_then(|l| l["speed_bps"].as_i64());
    assert_eq!(
        (link["speed_bps"].as_i64(), &link["forward_bps"]),
        (speed, &json!(5e7)),
        "{link:#}"
    );
    assert_eq!(link["used"].as_f64(), speed.map(|s| 5e9 / s as f64));
    assert!(!busy["drawing"]["lines"][0]["label"].is_null());
    // The one that nobody is looking at another way is as it was.
    let plain = c.ok("GET", &path, None).await?;
    assert_eq!(
        (&plain["drawing"], &plain["version"]),
        (&v["drawing"], &v["version"])
    );
    sentinel_server::maps::keep_up(&db.store, T0).await?;
    let kept = c.ok("GET", &format!("{path}?group=vlan"), None).await?;
    assert_eq!(kept["version"], vlan["version"]);

    // Changes by hand are places in the frames of sites.
    let change = json!({
        "view": { "group": "vlan" }, "revision": 0,
        "add": [{ "kind": "move", "host_id": h[SW1], "row": 0, "column": 4 }],
    });
    let r = c.send("POST", &format!("{path}/changes"), Some(change)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = c.send("GET", &format!("{path}?group=color"), None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn servers_are_known_by_what_they_say() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let pool = db.store.pool().clone();
    let nas: i64 = sqlx::query_scalar(
        "INSERT INTO hosts (folder_id, kind, name, check_mode) VALUES ($1, 'network', 'box-01', 'none') RETURNING id",
    )
    .bind(m.main)
    .fetch_one(&pool)
    .await?;
    connect(&c, m.hosts[SW1], nas).await?;
    let path = format!("/api/v2/maps/{}", m.all);
    let on = async |c: &mut Client, query: &str| -> Result<Vec<i64>> {
        Ok(ids(&c.ok("GET", &format!("{path}{query}"), None).await?))
    };
    assert!(on(&mut c, "").await?.contains(&nas), "a person said so");
    sqlx::query(
        "INSERT INTO neighbors (host_id, protocol, key, name, kind, peer_id, first_seen, last_seen)
         VALUES ($1, 'lldp', 'box-01', 'box-01', 'server', $2, now(), now())",
    )
    .bind(m.hosts[SW1])
    .bind(nas)
    .execute(&pool)
    .await?;
    assert!(!on(&mut c, "").await?.contains(&nas));
    assert!(on(&mut c, "?servers=true").await?.contains(&nas));
    // A router on a server has more than one side.
    connect(&c, m.hosts[3], nas).await?;
    assert!(on(&mut c, "").await?.contains(&nas));
    Ok(())
}

#[tokio::test]
async fn links_carry_their_traffic_and_state() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    // Where nothing reads them faster, somebody watching gets the same.
    let path = format!("/api/v2/maps/{}?watching=true", m.main);
    let pool = c.state.store.pool().clone();
    // The core sends 400 Mbit/s to sw-01 and gets 100 back.
    sqlx::query(
        "INSERT INTO device_values (host_id, instance, metric, value, at, kind)
         SELECT host_id, id::TEXT, v.metric, v.value, now(), 'gauge' FROM interfaces,
                (VALUES ('port.out', 4e8), ('port.in', 1e8), ('port.errors', 2)) v (metric, value)
         WHERE host_id = $1 AND name = 'to' || $2",
    )
    .bind(h[CORE])
    .bind(h[SW1])
    .execute(&pool)
    .await?;
    let find = |v: &Value| -> Value {
        v["links"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["a"]["host_id"] == h[CORE] && l["b"]["host_id"] == h[SW1])
            .unwrap()
            .clone()
    };
    let l = find(&c.ok("GET", &path, None).await?);
    assert_eq!(l["state"], "up");
    assert_eq!(l["used"], 40.0);
    assert_eq!((&l["forward_bps"], &l["back_bps"]), (&json!(4e8), &json!(1e8)));
    assert_eq!(l["errors"], 2.0);
    assert_eq!(l["basis"], "both_ends");
    assert_eq!(l["a"]["description"], "cable");

    // A port that is down breaks the line, and leaves it where it is.
    let before = c.ok("GET", &path, None).await?;
    sqlx::query("UPDATE interfaces SET oper_status = 'down' WHERE host_id = $1 AND name = 'to' || $2")
        .bind(h[SW1])
        .bind(h[CORE])
        .execute(&pool)
        .await?;
    let after = c.ok("GET", &path, None).await?;
    assert_eq!(find(&after)["state"], "down");
    assert_eq!(before["drawing"], after["drawing"]);

    // A port to the internet.
    sqlx::query("UPDATE interfaces SET role = 'wan' WHERE host_id = $1 AND name = 'to' || $2")
        .bind(h[FW])
        .bind(h[CORE])
        .execute(&pool)
        .await?;
    let v = c.ok("GET", &path, None).await?;
    let wan = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["basis"] == "port")
        .unwrap();
    assert_eq!(wan["a"]["host_id"], Value::Null);
    assert_eq!(wan["b"]["host_id"], h[FW]);
    Ok(())
}

#[tokio::test]
async fn standby_links_and_pairs_come_from_the_redundancy_groups() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = c.state.store.pool().clone();
    let path = format!("/api/v2/maps/{}", m.main);
    // A second firewall beside the first one, and a ring between switches.
    let fw2: i64 = sqlx::query_scalar(
        "INSERT INTO hosts (folder_id, kind, name, address, check_mode)
         VALUES ($1, 'network', 'fw-02', '10.20.0.99', 'none') RETURNING id",
    )
    .bind(m.main)
    .fetch_one(&pool)
    .await?;
    connect(&c, h[FW], fw2).await?;
    connect(&c, h[CORE], fw2).await?;
    let sw2 = h[SW1 + 1];
    let (_, ring) = connect(&c, h[SW1], sw2).await?;
    connect(&c, h[ANNEX], fw2).await?;
    let part = |v: &Value, a: i64, b: i64| -> Value {
        let ends = |l: &&Value| {
            let (x, y) = (&l["a"]["host_id"], &l["b"]["host_id"]);
            (*x == a && *y == b) || (*x == b && *y == a)
        };
        v["links"].as_array().unwrap().iter().find(ends).unwrap()["redundancy"].clone()
    };
    let flags = |v: &Value| -> (usize, usize) {
        let lines = v["drawing"]["lines"].as_array().unwrap();
        let count = |what: &str| lines.iter().filter(|l| l[what] == true).count();
        (count("standby"), count("pair"))
    };
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(part(&v, h[FW], fw2), Value::Null);
    assert_eq!(flags(&v), (0, 0));

    let group = |name: &'static str| {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO redundancy_groups (folder_id, name, all_down) VALUES ($1, $2, 'high') RETURNING id",
        )
        .bind(m.main)
        .bind(name)
        .fetch_one(&pool)
    };
    let (firewalls, uplinks) = (group("Firewalls").await?, group("Uplinks of sw-02").await?);
    sqlx::query(
        "INSERT INTO redundancy_members (group_id, place, used_for, host_id, interface_id)
         SELECT $1, 1, 'primary', $3, NULL::BIGINT UNION ALL SELECT $1, 2, 'backup', $4, NULL
         UNION ALL SELECT $2, 1, 'primary', NULL, id FROM interfaces WHERE host_id = $5 AND name = 'to' || $6
         UNION ALL SELECT $2, 2, 'backup', NULL, $7",
    )
    .bind(firewalls)
    .bind(uplinks)
    .bind(h[FW])
    .bind(fw2)
    .bind(sw2)
    .bind(h[CORE])
    .bind(ring)
    .execute(&pool)
    .await?;
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(part(&v, h[FW], fw2), "pair");
    assert_eq!(part(&v, h[CORE], fw2), "standby");
    assert_eq!(part(&v, h[SW1], sw2), "standby");
    // The primary ones say nothing, and neither does the only way to a
    // device, though it is on the backup.
    assert_eq!(part(&v, h[CORE], h[FW]), Value::Null);
    assert_eq!(part(&v, h[CORE], sw2), Value::Null);
    assert_eq!(flags(&v), (2, 1));
    let all = c.ok("GET", &format!("/api/v2/maps/{}", m.all), None).await?;
    assert_eq!(part(&all, fw2, h[ANNEX]), Value::Null);

    // It carries the traffic now: nothing moves.
    sqlx::query("UPDATE redundancy_groups SET state = 'on_backup' WHERE id = $1")
        .bind(uplinks)
        .execute(&pool)
        .await?;
    let now = c.ok("GET", &path, None).await?;
    assert_eq!(part(&now, h[SW1], sw2), "in_use");
    assert_eq!(part(&now, h[CORE], fw2), "standby");
    assert_eq!(now["drawing"], v["drawing"]);
    Ok(())
}

#[tokio::test]
async fn things_stay_and_tidying_can_be_taken_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let path = format!("/api/v2/maps/{}", m.all);
    let first = c.ok("GET", &path, None).await?;
    let r = c.send("DELETE", &format!("{path}/tidy"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // A switch goes while nobody looks: the map follows on its own.
    sqlx::query("DELETE FROM hosts WHERE id = $1")
        .bind(m.hosts[SW1])
        .execute(db.store.pool())
        .await?;
    sentinel_server::maps::keep_up(&db.store, T0).await?;
    let less = c.ok("GET", &path, None).await?;
    assert_eq!(less["version"], first["version"].as_i64().unwrap() + 1);
    let rect = |v: &Value, id: i64| {
        let boxes = v["drawing"]["nodes"].as_array().unwrap();
        boxes.iter().find(|b| b["devices"] == json!([id])).unwrap()["rect"].clone()
    };
    for host in [m.hosts[CORE], m.hosts[ANNEX]] {
        assert_eq!(rect(&less, host), rect(&first, host));
    }

    let tidy = c.ok("POST", &format!("{path}/tidy"), Some(json!({}))).await?;
    assert_eq!(tidy["tidied"]["by"], "noc");
    let back = c.ok("DELETE", &format!("{path}/tidy"), None).await?;
    assert_eq!(back["drawing"], less["drawing"]);
    assert_eq!(back["tidied"], Value::Null);
    let said: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'map.%' ORDER BY id")
            .fetch_all(db.store.pool())
            .await?;
    assert_eq!(said, ["map.tidy", "map.undo_tidy"]);
    Ok(())
}

#[tokio::test]
async fn a_scoped_user_sees_only_their_own_map() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut noc = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut noc).await?;
    let mut c = Client::new(&db, "annex", 2).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'annex'",
    )
    .bind(m.annex)
    .execute(db.store.pool())
    .await?;
    let list = c.ok("GET", "/api/v2/maps", None).await?;
    let seen: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_i64())
        .collect();
    assert_eq!(seen, [Some(m.annex)]);
    assert_eq!(list[0]["above"], json!([]));

    let v = c.ok("GET", &format!("/api/v2/maps/{}", m.annex), None).await?;
    assert_eq!(ids(&v), m.hosts[4..6]);
    assert_eq!(v["can_edit"], false);
    // The way out is there, not where it goes.
    assert_eq!(v["links"].as_array().unwrap().len(), 2);
    assert!(!v.to_string().contains("core-sw-01"));
    let core = m.hosts[CORE];
    assert!(
        cables(&v)
            .iter()
            .all(|(a, b)| *a != Some(core) && *b != Some(core))
    );

    // The switch at the other end goes down: only for who sees its site.
    sqlx::query("UPDATE hosts SET check_mode = 'icmp' WHERE id = $1")
        .bind(core)
        .execute(db.store.pool())
        .await?;
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status, last_check)
         VALUES ($1, '', 'DOWN', 'hard', '', '{}', now())",
    )
    .bind(core)
    .execute(db.store.pool())
    .await?;
    for (who, state) in [(&mut c, "up"), (&mut noc, "down")] {
        let v = who.ok("GET", &format!("/api/v2/maps/{}", m.annex), None).await?;
        let links = v["links"].as_array().unwrap();
        let out: Vec<_> = links
            .iter()
            .filter(|l| l["a"]["host_id"].is_null() || l["b"]["host_id"].is_null())
            .map(|l| l["state"].as_str().unwrap())
            .collect();
        assert_eq!(out, [state]);
    }

    for folder in [m.all, m.main, 1] {
        let r = c.send("GET", &format!("/api/v2/maps/{folder}"), None).await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        let r = c
            .send("POST", &format!("/api/v2/maps/{folder}/tidy"), Some(json!({})))
            .await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let r = c
        .send("POST", &format!("/api/v2/maps/{}/tidy", m.annex), Some(json!({})))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn a_host_leads_to_its_map() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let sw = m.hosts[ANNEX];
    let of = |id: i64| format!("/api/v2/hosts/{id}/map");
    assert_eq!(c.ok("GET", &of(sw), None).await?, json!({"folder": m.annex}));
    // A server and a printer are on none by themselves.
    for host in [7, 9] {
        let v = c.ok("GET", &of(m.hosts[host]), None).await?;
        assert_eq!(v, json!({"folder": null}));
    }
    // Hidden on the map of its site, it is still on that of the campus.
    let hide = json!({"revision": 0, "add": [{"kind": "hide", "host_id": sw}]});
    c.ok("POST", &format!("/api/v2/maps/{}/changes", m.annex), Some(hide))
        .await?;
    assert_eq!(c.ok("GET", &of(sw), None).await?, json!({"folder": m.all}));

    let mut other = Client::new(&db, "annex", 2).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'annex'",
    )
    .bind(m.annex)
    .execute(db.store.pool())
    .await?;
    // No map above what they can see is named.
    assert_eq!(other.ok("GET", &of(sw), None).await?, json!({"folder": null}));
    let next = other.ok("GET", &of(m.hosts[ANNEX + 1]), None).await?;
    assert_eq!(next, json!({"folder": m.annex}));
    let r = other.send("GET", &of(m.hosts[CORE]), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

fn boxed(v: &Value, id: i64) -> Option<Value> {
    let boxes = v["drawing"]["nodes"].as_array().unwrap();
    Some(
        boxes
            .iter()
            .find(|b| b["devices"].as_array().unwrap().contains(&json!(id)))?["rect"]
            .clone(),
    )
}

#[tokio::test]
async fn a_map_is_changed_by_hand() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = db.store.pool().clone();
    let path = format!("/api/v2/maps/{}", m.all);
    let first = c.ok("GET", &path, None).await?;
    assert_eq!((&first["revision"], &first["changes"]), (&json!(0), &json!([])));
    let main = json!({ "site": m.main });
    let hidden: i64 = sqlx::query_scalar("SELECT id FROM links WHERE a_host_id = $1 AND b_host_id = $2")
        .bind(h[CORE])
        .bind(h[3])
        .fetch_one(&pool)
        .await?;
    let service: i64 = sqlx::query_scalar(
        "INSERT INTO services (host_id, name, kind) VALUES ($1, 'Replication lag', 'push') RETURNING id",
    )
    .bind(h[ANNEX])
    .fetch_one(&pool)
    .await?;
    let add = json!([
        {"kind": "move", "host_id": h[SW1], "row": 3, "column": 9},
        {"kind": "name", "host_id": h[CORE], "name": "  Main   switch "},
        {"kind": "name", "site_id": m.annex, "name": "DR site"},
        {"kind": "note", "ground": main, "row": 0, "column": 6, "text": "Fiber moves on Jan 12"},
        {"kind": "zone", "ground": {"site": m.annex}, "row": 2, "column": 0, "rows": 1, "units": 3, "name": "Lab"},
        {"kind": "link", "from": h[3], "to": h[5], "label": "Replication", "service_id": service},
        {"kind": "link", "from": h[5], "to": h[SW1], "label": "Dark fiber", "cable": true},
        {"kind": "hide", "link_id": hidden},
    ]);
    let body = json!({ "revision": 0, "add": add });

    // Trying it out keeps nothing.
    let tried = c
        .ok("POST", &format!("{path}/changes/preview"), Some(body.clone()))
        .await?;
    assert_ne!(boxed(&tried, h[SW1]), boxed(&first, h[SW1]));
    assert_eq!(tried["changes"].as_array().unwrap().len(), 8);
    assert_eq!(c.ok("GET", &path, None).await?["drawing"], first["drawing"]);

    let saved = c
        .ok("POST", &format!("{path}/changes"), Some(body.clone()))
        .await?;
    assert_eq!(boxed(&saved, h[SW1]), boxed(&tried, h[SW1]));
    assert_eq!(
        (&saved["revision"], &saved["changed"]["by"]),
        (&json!(1), &json!("noc"))
    );
    assert_eq!(device(&saved, h[CORE])["label"], "Main switch");
    assert_eq!(device(&saved, h[CORE])["name"], "core-sw-01");
    assert!(
        saved["sites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["label"] == "DR site" && s["name"] == "Annex")
    );
    assert_eq!(saved["drawing"]["notes"].as_array().unwrap().len(), 1);
    assert_eq!(saved["drawing"]["zones"].as_array().unwrap().len(), 1);
    let links = |v: &Value| v["links"].as_array().unwrap().clone();
    assert!(links(&saved).iter().all(|l| l["id"] != hidden));
    let line = |v: &Value, label: &str| links(v).into_iter().find(|l| l["label"] == label);
    let replication = line(&saved, "Replication").unwrap();
    assert_eq!(
        (&replication["line"], &replication["service"]["state"]),
        (&json!(true), &json!("pending"))
    );
    let fiber = line(&saved, "Dark fiber").unwrap();
    assert_eq!(
        (&fiber["line"], &fiber["basis"]),
        (&json!(false), &json!("person"))
    );

    // Whoever began before that gets a warning, and changes nothing.
    let r = c.send("POST", &format!("{path}/changes"), Some(body)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.to_string().contains("noc changed this map"), "{}", r.body);

    // The same with other things shown, and on another map only the cable.
    let bare = c.ok("GET", &format!("{path}?fold=3&servers=true"), None).await?;
    assert_eq!(device(&bare, h[CORE])["label"], "Main switch");
    assert_eq!(bare["drawing"]["notes"].as_array().unwrap().len(), 1);
    let annex = c.ok("GET", &format!("/api/v2/maps/{}", m.annex), None).await?;
    assert_eq!(
        (&annex["changes"], annex["links"].as_array().unwrap().len()),
        (&json!([]), 3)
    );

    // Tidying up leaves it alone, and all of it can be taken back.
    let tidy = c.ok("POST", &format!("{path}/tidy"), Some(json!({}))).await?;
    assert_eq!(tidy["drawing"]["notes"].as_array().unwrap().len(), 1);
    c.ok("DELETE", &format!("{path}/tidy"), None).await?;
    let ids: Vec<&Value> = saved["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["id"])
        .collect();
    let back = c
        .ok(
            "POST",
            &format!("{path}/changes"),
            Some(json!({ "revision": 1, "remove": ids })),
        )
        .await?;
    assert_eq!(back["changes"], json!([]));
    assert_eq!(links(&back).len(), links(&first).len());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM links WHERE by_person")
        .fetch_one(&pool)
        .await?;
    assert_eq!(left, 0);
    let said: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'map.%' ORDER BY id")
            .fetch_all(&pool)
            .await?;
    assert_eq!(said, ["map.edit", "map.tidy", "map.undo_tidy", "map.edit"]);
    Ok(())
}

#[tokio::test]
async fn a_site_is_put_in_the_center() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let path = format!("/api/v2/maps/{}", m.all);
    let first = c.ok("GET", &path, None).await?;
    let boxes = c.ok("GET", &format!("{path}/sites"), None).await?;
    assert_ne!(boxes["drawing"]["main"], json!(m.annex));

    let center = |site: i64| json!({ "kind": "center", "site_id": site });
    let bad = json!({ "revision": 0, "add": [center(999_999)] });
    let r = c.send("POST", &format!("{path}/changes"), Some(bad)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Only the last one counts.
    let add = json!({ "revision": 0, "add": [center(m.main), center(m.annex)] });
    let saved = c.ok("POST", &format!("{path}/changes"), Some(add)).await?;
    assert_eq!(saved["drawing"]["center"], json!(m.annex));
    let changes = saved["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (&changes[0]["kind"], &changes[0]["site"]),
        (&json!("center"), &json!("Annex"))
    );
    assert_eq!(c.ok("GET", &path, None).await?["drawing"], saved["drawing"]);
    let around = c.ok("GET", &format!("{path}/sites"), None).await?;
    assert_eq!(around["drawing"]["main"], json!(m.annex));
    // Frames that are no sites have no such center.
    let vlans = c.ok("GET", &format!("{path}?group=vlan"), None).await?;
    assert_ne!(vlans["drawing"]["center"], json!(m.annex));

    // Choosing another one replaces it, and all of it can be taken back.
    let add = json!({ "revision": 1, "add": [center(m.main)] });
    let other = c.ok("POST", &format!("{path}/changes"), Some(add)).await?;
    assert_eq!(other["drawing"]["center"], json!(m.main));
    let id = &other["changes"][0]["id"];
    let undo = json!({ "revision": 2, "remove": [id] });
    let back = c.ok("POST", &format!("{path}/changes"), Some(undo)).await?;
    assert_eq!(back["drawing"], first["drawing"]);
    let again = c.ok("GET", &format!("{path}/sites"), None).await?;
    assert_eq!(again["drawing"], boxes["drawing"]);
    Ok(())
}

#[tokio::test]
async fn a_drawn_cable_replaces_a_link_that_is_not_certain() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = c.state.store.pool().clone();
    let path = format!("/api/v2/maps/{}", m.main);
    // Nobody said it: it comes from a MAC table, with one port only.
    let port: i64 = sqlx::query_scalar(
        "UPDATE links SET basis = 'worked_out', sources = '{mac_table}', b_port_id = NULL
         WHERE a_host_id = $1 AND b_host_id = $2 RETURNING a_port_id",
    )
    .bind(h[CORE])
    .bind(h[SW1])
    .fetch_one(&pool)
    .await?;
    let between = |v: &Value| -> Vec<String> {
        let links = v["links"].as_array().unwrap().iter();
        links
            .filter(|l| {
                let (a, b) = (&l["a"]["host_id"], &l["b"]["host_id"]);
                (*a == h[CORE] && *b == h[SW1]) || (*a == h[SW1] && *b == h[CORE])
            })
            .map(|l| l["basis"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(between(&c.ok("GET", &path, None).await?), ["worked_out"]);
    let add = json!([{"kind": "link", "from": h[SW1], "to": h[CORE], "to_port": port, "cable": true}]);
    let body = json!({ "revision": 0, "add": add });
    let tried = c
        .ok("POST", &format!("{path}/changes/preview"), Some(body.clone()))
        .await?;
    assert_eq!(between(&tried), ["person"]);
    let ports = tried["links"].as_array().unwrap().iter();
    assert_eq!(ports.filter(|l| l["b"]["port_id"] == port).count(), 1);
    assert_eq!(between(&c.ok("GET", &path, None).await?), ["worked_out"]);
    let saved = c.ok("POST", &format!("{path}/changes"), Some(body)).await?;
    assert_eq!(between(&saved), ["person"]);
    // The port is in a cable that is certain now.
    let again = json!({ "revision": 1, "add": [
        {"kind": "link", "from": h[CORE], "from_port": port, "to": h[SW1 + 1], "cable": true}
    ]});
    let r = c.send("POST", &format!("{path}/changes"), Some(again)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body.to_string().contains("already has a cable"), "{}", r.body);
    Ok(())
}

/// CDP alone can come through a switch that does not speak it, so a person who
/// draws the real cable is right. What LLDP says is not drawn over.
#[tokio::test]
async fn a_drawn_cable_replaces_what_only_cdp_says() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = c.state.store.pool().clone();
    let path = format!("/api/v2/maps/{}", m.main);
    let port: i64 = sqlx::query_scalar(
        "UPDATE links SET basis = 'one_end', sources = '{lldp}', b_port_id = NULL
         WHERE a_host_id = $1 AND b_host_id = $2 RETURNING a_port_id",
    )
    .bind(h[CORE])
    .bind(h[SW1])
    .fetch_one(&pool)
    .await?;
    let body = json!({ "revision": 0, "add": [
        {"kind": "link", "from": h[CORE], "from_port": port, "to": h[SW1 + 1], "cable": true}
    ]});
    let r = c
        .send("POST", &format!("{path}/changes/preview"), Some(body.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    sqlx::query("UPDATE links SET sources = '{cdp}' WHERE a_port_id = $1")
        .bind(port)
        .execute(&pool)
        .await?;
    c.ok("POST", &format!("{path}/changes/preview"), Some(body.clone()))
        .await?;
    let saved = c.ok("POST", &format!("{path}/changes"), Some(body)).await?;
    let at_port: Vec<(&Value, &Value)> = saved["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["a"]["port_id"] == port || l["b"]["port_id"] == port)
        .map(|l| (&l["a"]["host_id"], &l["b"]["host_id"]))
        .collect();
    assert_eq!(at_port.len(), 1, "{at_port:?}");
    assert!(
        [at_port[0].0, at_port[0].1].contains(&&json!(h[SW1 + 1])),
        "{at_port:?}"
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn only_what_makes_sense_can_be_changed() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let far = h[8];
    let path = format!("/api/v2/maps/{}/changes/preview", m.all);
    let used: i64 = sqlx::query_scalar("SELECT id FROM interfaces WHERE host_id = $1 LIMIT 1")
        .bind(h[FW])
        .fetch_one(db.store.pool())
        .await?;
    for bad in [
        json!({"kind": "move", "host_id": far, "row": 0, "column": 0}),
        json!({"kind": "name", "host_id": h[0], "name": " "}),
        json!({"kind": "name", "name": "Nothing"}),
        json!({"kind": "hide"}),
        json!({"kind": "hide", "link_id": 999_999}),
        json!({"kind": "note", "ground": "shared", "row": 0, "column": 0, "text": "x".repeat(121)}),
        json!({"kind": "link", "from": h[0], "to": h[0]}),
        json!({"kind": "link", "from": h[0], "to": far}),
        json!({"kind": "link", "from": h[0], "to": h[5], "cable": true, "from_port": used}),
        json!({"kind": "link", "from": h[5], "to": h[0], "cable": true, "from_port": used}),
        json!({"kind": "link", "from": h[0], "to": h[5], "service_id": 999_999}),
    ] {
        let r = c.send("POST", &path, Some(json!({ "add": [bad] }))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {}", r.body);
    }
    let zone = |column: i32| {
        json!({"kind": "zone", "ground": {"site": m.main}, "row": 0, "column": column, "rows": 2, "units": 4,
               "name": "Room"})
    };
    let r = c
        .send("POST", &path, Some(json!({ "add": [zone(0), zone(2)] })))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.to_string().contains("overlap"));

    // Someone who may only look cannot.
    let mut viewer = Client::new(&db, "viewer", 3).await?;
    let r = viewer.send("POST", &path, Some(json!({}))).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn the_geographic_map_knows_the_links_between_sites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let v = c.ok("GET", "/api/v2/maps/places", None).await?;
    assert_eq!(v["tiles"], Value::Null, "off until somebody turns it on");
    let links = v["links"].as_array().unwrap();
    // Main to Annex, and Main to the far office; not the cables within one.
    assert_eq!(links.len(), 2, "{v}");
    let annex = links.iter().find(|l| l["b"] == m.annex).unwrap();
    assert_eq!(annex["a"], m.main);
    assert_eq!(annex["links"].as_array().unwrap().len(), 1);
    assert_eq!(annex["links"][0]["state"], "up");

    // A switch that is down counts, but not in downtime or elsewhere.
    sqlx::query("UPDATE hosts SET check_mode = 'icmp' WHERE id = $1")
        .bind(m.hosts[ANNEX])
        .execute(db.store.pool())
        .await?;
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status, last_check)
         VALUES ($1, '', 'DOWN', 'hard', '', '{}', now())",
    )
    .bind(m.hosts[ANNEX])
    .execute(db.store.pool())
    .await?;
    // Not while the second look at it is still to come.
    let soft = async |kind: &str| -> Result<()> {
        sqlx::query("UPDATE check_status SET state_type = $1, status = '{\"hard_state\": \"UP\"}'")
            .bind(kind)
            .execute(db.store.pool())
            .await?;
        Ok(())
    };
    let path = format!("/api/v2/maps/{}", m.annex);
    let shown = |v: &Value| {
        let mut all = v["devices"].as_array().into_iter().flatten();
        all.find(|d| d["id"] == m.hosts[ANNEX])
            .map(|d| d["state"].clone())
    };
    soft("soft").await?;
    assert_eq!(shown(&c.ok("GET", &path, None).await?), Some(json!("up")));
    soft("hard").await?;
    assert_eq!(shown(&c.ok("GET", &path, None).await?), Some(json!("down")));
    let list = c.ok("GET", "/api/v2/maps", None).await?;
    let down = |id: i64| {
        let all = list.as_array().unwrap();
        all.iter().find(|f| f["id"] == id).unwrap()["down"].as_i64()
    };
    assert_eq!(
        (down(m.all), down(m.annex), down(m.main)),
        (Some(1), Some(1), Some(0))
    );

    // Its own map server needs an address, and only a plain one.
    let put = |changes: Value| Some(json!({ "changes": changes }));
    for bad in [
        json!({"maps.tiles": "own"}),
        json!({"maps.tiles": "own", "maps.tiles_url": "https://a; script-src */{z}/{x}/{y}.png"}),
    ] {
        let r = c.send("PUT", "/api/v2/settings", put(bad)).await?;
        assert!(r.status.is_client_error(), "{}", r.body);
        assert!(
            r.body["error"]["fields"]["maps.tiles_url"].is_string(),
            "{}",
            r.body
        );
    }
    c.ok(
        "PUT",
        "/api/v2/settings",
        put(json!({"maps.tiles": "own", "maps.tiles_url": "https://maps.example.org/{z}/{x}/{y}.png"})),
    )
    .await?;
    let v = c.ok("GET", "/api/v2/maps/places", None).await?;
    assert_eq!(v["tiles"]["url"], "https://maps.example.org/{z}/{x}/{y}.png");

    // Someone who sees only the annex learns of no other site.
    let mut viewer = Client::new(&db, "annex", 2).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'annex'",
    )
    .bind(m.annex)
    .execute(db.store.pool())
    .await?;
    let v = viewer.ok("GET", "/api/v2/maps/places", None).await?;
    assert_eq!(v["links"], json!([]));
    let r = viewer
        .send("PUT", "/api/v2/settings", put(json!({"maps.tiles": "off"})))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn a_map_with_one_box_per_site() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let pool = db.store.pool();
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let site = |v: &Value, id: i64| {
        let all = v["sites"].as_array().unwrap().clone();
        all.into_iter().find(|s| s["id"] == id).unwrap()
    };
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    assert_eq!(v["sites"].as_array().unwrap().len(), 3);
    assert_eq!(
        (v["links"].as_array().unwrap().len(), &v["drawing"]["main"]),
        (2, &json!(m.main))
    );
    assert_eq!(v["drawing"]["internet"], Value::Null);
    let ends = v["hosts"].as_array().unwrap();
    assert!(
        ends.iter()
            .any(|h| h["id"] == m.hosts[ANNEX] && h["site_id"] == m.annex)
    );
    let main = site(&v, m.main);
    assert_eq!(
        (&main["head"], &main["devices"]),
        (&json!("core-sw-01"), &json!(4))
    );
    // In the folder of the campus, the far office is not there.
    let campus_only = c
        .ok("GET", &format!("/api/v2/maps/{}/sites", m.all), None)
        .await?;
    assert_eq!(campus_only["sites"].as_array().unwrap().len(), 2);
    assert!(!campus_only.to_string().contains("Far office"));

    // A line to the internet, and how long a ping takes.
    sqlx::query(
        "UPDATE interfaces SET role = 'wan' WHERE id = (SELECT min(id) FROM interfaces WHERE host_id = $1)",
    )
    .bind(m.hosts[FW])
    .execute(pool)
    .await?;
    sqlx::query("UPDATE hosts SET check_mode = 'icmp' WHERE id = $1")
        .bind(m.hosts[ANNEX])
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status, last_check)
         VALUES ($1, '', 'UP', 'hard', '', '{}', now())",
    )
    .bind(m.hosts[ANNEX])
    .execute(pool)
    .await?;
    sqlx::query(
        "WITH s AS (INSERT INTO series (host_id, service, metric, kind) VALUES ($1, '', 'rtt_avg', 'gauge')
                    RETURNING id)
         INSERT INTO metrics (series_id, at, value) SELECT id, now(), 4.5 FROM s",
    )
    .bind(m.hosts[ANNEX])
    .execute(pool)
    .await?;
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    assert!(v["drawing"]["internet"].is_object());
    assert_eq!(v["internet"].as_array().unwrap().len(), 1);
    assert_eq!(site(&v, m.annex)["latency_ms"], 4.5);

    // A site with no cable that anyone knows of: a circuit leads there.
    let depot = c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Depot", "site": {}})),
        )
        .await?["id"]
        .as_i64()
        .unwrap();
    let circuits = format!("/api/v2/folders/{depot}/circuits");
    let add = |name: &str, to: Value, used_for: &str| json!({"name": name, "used_for": used_for, "leads_to": to, "down_bps": 200_000_000});
    let r = c
        .send("POST", &circuits, Some(add("Itself", json!(depot), "primary")))
        .await?;
    assert!(r.body["error"]["fields"]["leads_to"].is_string(), "{}", r.body);
    let r = c
        .send("POST", &circuits, Some(add("No site", json!(m.all), "primary")))
        .await?;
    assert!(r.body["error"]["fields"]["leads_to"].is_string(), "{}", r.body);
    let made = c
        .ok("POST", &circuits, Some(add("MPLS", json!(m.main), "primary")))
        .await?;
    assert_eq!(made["leads_to"], m.main);
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    let links = v["links"].as_array().unwrap();
    let mpls = links.iter().find(|l| l["b"] == depot).unwrap();
    assert_eq!(
        (&mpls["a"], &mpls["circuits"][0]["name"]),
        (&json!(m.main), &json!("MPLS"))
    );
    assert_eq!(mpls["circuits"][0]["speed_bps"], 200_000_000);
    assert_eq!(mpls["links"], json!([]));
    assert_eq!(site(&v, depot)["head"], Value::Null);

    // Who sees only the annex learns of nothing else.
    let mut viewer = Client::new(&db, "annex", 2).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'annex'",
    )
    .bind(m.annex)
    .execute(pool)
    .await?;
    let r = viewer.send("GET", "/api/v2/maps/1/sites", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let v = viewer
        .ok("GET", &format!("/api/v2/maps/{}/sites", m.annex), None)
        .await?;
    assert_eq!(
        (v["sites"].as_array().unwrap().len(), &v["links"]),
        (1, &json!([]))
    );
    assert!(!v.to_string().contains("core-sw-01"));
    Ok(())
}

#[tokio::test]
async fn a_vpn_tunnel_links_two_sites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let pool = db.store.pool();
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    // The annex has no cable to the main site, but both firewalls know a tunnel.
    sqlx::query("DELETE FROM links WHERE a_host_id = $1 AND b_host_id = $2")
        .bind(m.hosts[CORE])
        .bind(m.hosts[ANNEX])
        .execute(pool)
        .await?;
    let tell = async |host: i64, name: &str, metric: &str, text: Option<&str>, value: Option<f64>| {
        sqlx::query(
            "INSERT INTO device_values (host_id, metric, instance, kind, text, value, at)
             VALUES ($1, $2, $3, CASE WHEN $4::TEXT IS NULL THEN 'gauge' ELSE 'text' END, $4, $5, now())
             ON CONFLICT (host_id, metric, instance) DO UPDATE SET text = EXCLUDED.text",
        )
        .bind(host)
        .bind(metric)
        .bind(name)
        .bind(text)
        .bind(value)
        .execute(pool)
        .await
    };
    let (main, annex) = ("198.51.100.1", "203.0.113.1");
    for (host, name, local, gateway) in [
        (m.hosts[FW], "to-annex", main, annex),
        (m.hosts[ANNEX], "to-main", annex, main),
    ] {
        tell(host, name, "tunnel_state", Some("Up"), None).await?;
        tell(host, name, "tunnel_local", Some(local), None).await?;
        tell(host, name, "tunnel_gateway", Some(gateway), None).await?;
        tell(host, name, "tunnel_in", None, Some(2_000_000.0)).await?;
    }
    let between = |v: &Value| {
        let (a, b) = (m.main.min(m.annex), m.main.max(m.annex));
        let all = v["links"].as_array().unwrap().clone();
        let own = all.into_iter().find(|l| l["a"] == a && l["b"] == b);
        own.map(|l| l["links"].clone())
    };
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    let links = between(&v).unwrap();
    assert_eq!(links.as_array().unwrap().len(), 1, "{links}");
    let t = &links[0];
    assert_eq!((&t["state"], &t["basis"]), (&json!("up"), &json!("both_ends")));
    assert_eq!(t["sources"], json!(["vpn"]));
    assert_eq!(
        (&t["a"]["port"], &t["b"]["port"]),
        (&json!("to-annex"), &json!("to-main"))
    );
    let ends = v["hosts"].as_array().unwrap();
    assert!(
        ends.iter()
            .any(|h| h["id"] == m.hosts[FW] && h["name"] == "fw-01")
    );

    // The map of one end leads to the other, over the tunnel.
    let v = c.ok("GET", &format!("/api/v2/maps/{}", m.annex), None).await?;
    assert_eq!(v["neighbors"], json!([{"id": m.main, "name": "Main"}]));
    let links = v["links"].as_array().unwrap();
    let t = links.iter().find(|l| l["sources"] == json!(["vpn"])).unwrap();
    let there = if t["a"]["host_id"].is_null() {
        &t["a"]
    } else {
        &t["b"]
    };
    assert_eq!(
        (&there["site_id"], &there["port"]),
        (&json!(m.main), &Value::Null)
    );

    // Down, but nobody watches it: that can be how it should be.
    tell(m.hosts[FW], "to-annex", "tunnel_state", Some("Down"), None).await?;
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    assert_eq!(between(&v).unwrap()[0]["state"], "unknown");

    // Without the tunnel, two that exchange routes say that there is a way.
    sqlx::query("DELETE FROM device_values").execute(pool).await?;
    assert_eq!(between(&c.ok("GET", "/api/v2/maps/1/sites", None).await?), None);
    for (host, peer) in [(m.hosts[CORE], "10.20.0.5"), (m.hosts[ANNEX], "10.20.0.2")] {
        sqlx::query(
            "INSERT INTO device_values (host_id, metric, instance, kind, value, at)
             VALUES ($1, 'ospf_neighbor_state', $2, 'gauge', 8, now())",
        )
        .bind(host)
        .bind(peer)
        .execute(pool)
        .await?;
    }
    let v = c.ok("GET", "/api/v2/maps/1/sites", None).await?;
    let l = &between(&v).unwrap()[0];
    assert_eq!((&l["state"], &l["sources"]), (&json!("up"), &json!(["ospf"])));
    let map = c.ok("GET", "/api/v2/maps/1?routing=true", None).await?;
    assert!(cables(&map).contains(&(Some(m.hosts[CORE]), Some(m.hosts[ANNEX]))));

    // Who sees only the annex learns nothing of the other end.
    let mut viewer = Client::new(&db, "annex", 2).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'annex'",
    )
    .bind(m.annex)
    .execute(pool)
    .await?;
    let v = viewer
        .ok("GET", &format!("/api/v2/maps/{}/sites", m.annex), None)
        .await?;
    assert_eq!(v["links"], json!([]));
    assert!(!v.to_string().contains("fw-01"));
    let v = viewer
        .ok("GET", &format!("/api/v2/maps/{}", m.annex), None)
        .await?;
    assert_eq!(v["neighbors"], json!([]));
    assert!(!v.to_string().contains("Main") && !v.to_string().contains("core-01"));
    Ok(())
}

#[tokio::test]
async fn what_a_host_is_reached_through_shows_until_a_link_is_seen() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let m = campus(&mut c).await?;
    let h = m.hosts.clone();
    let pool = c.state.store.pool().clone();
    let path = format!("/api/v2/maps/{}", m.main);
    // One whose link is known, one behind another without any, and one that
    // is reached through a device that is not on this map.
    sqlx::query("DELETE FROM links WHERE a_host_id = $1 AND b_host_id = $2")
        .bind(h[CORE])
        .bind(h[SW2])
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO host_parents (host_id, parent_id, source)
         VALUES ($1, $2, 'person'), ($3, $1, 'person'), ($2, $4, 'traceroute')",
    )
    .bind(h[SW1])
    .bind(h[CORE])
    .bind(h[SW2])
    .bind(h[ANNEX])
    .execute(&pool)
    .await?;

    let reached = |v: &Value| -> Vec<Value> {
        let all = v["links"].as_array().unwrap().iter();
        all.filter(|l| l["basis"] == "reached").cloned().collect()
    };
    let v = c.ok("GET", &path, None).await?;
    let [line] = &reached(&v)[..] else {
        panic!("{}", v["links"]);
    };
    assert_eq!(
        (&line["a"]["host_id"], &line["b"]["host_id"]),
        (&json!(h[SW2]), &json!(h[SW1]))
    );
    assert_eq!(line["sources"], json!(["person"]));
    assert_eq!(
        (&line["state"], &line["line"]),
        (&json!("unknown"), &json!(false))
    );
    assert_eq!(v["drawing"]["plain"], false);
    // It is no link that can be hidden, and none on the map of what routes.
    let hide = json!({"revision": v["revision"], "add": [{"kind": "hide", "link_id": line["id"]}]});
    let r = c.send("POST", &format!("{path}/changes"), Some(hide)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let v = c.ok("GET", &format!("{path}?routing=true"), None).await?;
    assert_eq!(reached(&v), Vec::<Value>::new());

    // It gives way to a link, and does not come back when somebody hides that.
    connect(&c, h[SW1], h[SW2]).await?;
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(reached(&v), Vec::<Value>::new());
    assert!(cables(&v).contains(&(Some(h[SW1]), Some(h[SW2]))));
    sqlx::query("UPDATE links SET hidden = true WHERE a_host_id = $1 AND b_host_id = $2")
        .bind(h[SW1])
        .bind(h[SW2])
        .execute(&pool)
        .await?;
    let v = c.ok("GET", &path, None).await?;
    assert_eq!(reached(&v), Vec::<Value>::new());
    Ok(db.drop_db().await?)
}
