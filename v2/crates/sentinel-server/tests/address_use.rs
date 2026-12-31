//! Which addresses are in use (phase 4, F7), against a test database (they skip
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
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::address_use as store;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::stations::{self, HasAddress, OnPort, Whole};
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

/// A site HQ and a site Annex, a firewall at HQ with the VLAN interfaces
/// `office` and `Vlan60`, and a core switch.
struct Place {
    hq: i64,
    annex: i64,
    fw: i64,
    sw: i64,
    office: i64,
    vlan60: i64,
    port: i64,
}

async fn place(c: &mut Client, db: &TestDb) -> Result<Place> {
    let mut ids = Vec::new();
    for (name, networks) in [("HQ", json!([])), ("Annex", json!(["10.20.88.0/22"]))] {
        let site = json!({"name": name, "parent_id": 1, "site": {"networks": networks}});
        ids.push(
            c.ok("POST", "/api/v2/folders", Some(site)).await?["id"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    for (name, address) in [("fw-hq-01", "10.20.0.1"), ("core-sw-01", "10.20.60.9")] {
        let host = json!({"name": name, "folder_id": ids[0], "address": address, "check": {"mode": "icmp"}});
        ids.push(
            c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    let (hq, annex, fw, sw) = (ids[0], ids[1], ids[2], ids[3]);
    let ports: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO interfaces (host_id, key, name, description, if_index, mac, kind)
         SELECT h, n, n, d, i, m::MACADDR, 'physical' FROM (VALUES
             ($1::BIGINT, 'office', 'Office', 1, '02:00:00:00:01:01'), ($1, 'Vlan60', '', 2, '02:00:00:00:01:02'),
             ($2, '0/1', '', 1, '02:00:00:00:02:01')) v (h, n, d, i, m) RETURNING id",
    )
    .bind(fw)
    .bind(sw)
    .fetch_all(db.store.pool())
    .await?;
    let mut conn = db.store.pool().acquire().await?;
    let own = [
        (ports[0], "10.20.50.1/24".parse()?),
        (ports[1], "10.20.60.1/24".parse()?),
        // A provider's network is not ours to count.
        (ports[1], "203.0.113.2/29".parse()?),
    ];
    store::sync_own(&mut conn, fw, &own, now()).await?;
    Ok(Place {
        hq,
        annex,
        fw,
        sw,
        office: ports[0],
        vlan60: ports[1],
        port: ports[2],
    })
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn mac(n: u8) -> String {
    format!("00:00:5e:00:53:{n:02x}")
}

/// What the firewall has in its ARP table: port, last part and device.
async fn knows(db: &TestDb, p: &Place, all: &[(i64, &str, u8)], at: i64) -> Result<()> {
    let all: Vec<HasAddress> = all
        .iter()
        .map(|(port, address, n)| HasAddress {
            interface_id: Some(*port),
            address: (*address).to_owned(),
            mac: mac(*n),
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    stations::sync_arp(&mut tx, p.fw, &all, true, at).await?;
    tx.commit().await?;
    Ok(())
}

fn of<'a>(all: &'a Value, network: &str) -> &'a Value {
    let mut all = all.as_array().into_iter().flatten();
    all.find(|s| s["network"] == network).unwrap_or(&Value::Null)
}

const OFFICE: &str = "/api/v2/address-use/subnet?network=10.20.50.0/24";

#[tokio::test]
async fn subnets_and_what_is_in_use() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let (o, at) = (p.office, now());
    let day = 86_400;
    // .20 changed hands once, .77 is used by two at once, .90 left days ago.
    knows(&db, &p, &[(o, "10.20.50.90", 9)], at - 6 * day).await?;
    knows(
        &db,
        &p,
        &[(o, "10.20.50.20", 2), (o, "10.20.50.77", 7)],
        at - 1200,
    )
    .await?;
    knows(&db, &p, &[(o, "10.20.50.20", 3), (o, "10.20.50.77", 8)], at - 900).await?;
    let last = [
        (o, "10.20.50.20", 3),
        (o, "10.20.50.77", 7),
        (o, "10.20.50.21", 4),
        (o, "10.20.50.255", 5),
        (p.vlan60, "10.20.60.5", 6),
    ];
    knows(&db, &p, &last, at - 600).await?;
    let mut conn = db.store.pool().acquire().await?;
    let on: Vec<OnPort> = [3, 4, 7]
        .iter()
        .map(|n| OnPort {
            vlan: 50,
            mac: mac(*n),
            interface_id: p.port,
        })
        .collect();
    stations::sync_macs(&mut conn, p.sw, &on, &Whole::All, at - 600).await?;
    for (address, name, there) in [
        ("10.20.50.21", "pc-21.example.org", "10.20.50.21"),
        ("10.20.50.90", "old-pc.example.org", "10.20.50.112"),
    ] {
        let there = [there.to_owned()];
        sentinel_store::connected::named(&mut conn, address, Some(name), None, Some(&there), at).await?;
    }
    drop(conn);

    let all = c.ok("GET", "/api/v2/address-use", None).await?;
    assert_eq!(all.as_array().map(Vec::len), Some(2), "{all}");
    let office = of(&all, "10.20.50.0/24");
    // The firewall itself, .20, .21 and .77; nobody can have .255.
    assert_eq!(
        [
            &office["size"],
            &office["used"],
            &office["today"],
            &office["twice"],
            &office["dns"]
        ],
        [&json!(254), &json!(5), &json!(4), &json!(1), &json!(1)],
        "{office}"
    );
    assert_eq!(
        (&office["name"], &office["named"]),
        (&json!("Office"), &json!(false))
    );
    assert_eq!(
        (&office["vlan"], &office["vlan_from"]),
        (&json!(50), &json!("switches"))
    );
    assert_eq!(
        (&office["folder"], &office["folder_set"]),
        (&json!("HQ"), &json!(false))
    );
    assert_eq!(office["routers"][0]["address"], "10.20.50.1");
    let sixty = of(&all, "10.20.60.0/24");
    assert_eq!(
        (&sixty["vlan"], &sixty["vlan_from"]),
        (&json!(60), &json!("port"))
    );
    // With the switch, which is a host there and does not answer.
    assert_eq!((&sixty["used"], &sixty["today"]), (&json!(3), &json!(2)));

    let one = c.ok("GET", OFFICE, None).await?;
    assert_eq!(
        (&one["part"], one["parts"].as_array().map(Vec::len)),
        (&json!("10.20.50.0"), Some(1))
    );
    let addresses: Vec<_> = one["addresses"].as_array().into_iter().flatten().collect();
    let names: Vec<_> = addresses.iter().filter_map(|a| a["address"].as_str()).collect();
    assert_eq!(
        names,
        [
            "10.20.50.1",
            "10.20.50.20",
            "10.20.50.21",
            "10.20.50.77",
            "10.20.50.90"
        ]
    );
    assert_eq!(addresses[0]["devices"][0]["host"]["name"], "fw-hq-01");
    assert_eq!(addresses[1]["devices"][0]["mac"], json!(mac(3)));
    assert_eq!(addresses[2]["devices"][0]["name"], "pc-21.example.org");
    assert_eq!(addresses[2]["devices"][0]["place"]["on"]["name"], "core-sw-01");
    assert_eq!(
        (
            &addresses[3]["twice"],
            addresses[3]["devices"].as_array().map(Vec::len)
        ),
        (&json!(true), Some(2))
    );
    assert_eq!(
        (&addresses[4]["today"], &addresses[4]["dns"]["points_to"]),
        (&json!(false), &json!(["10.20.50.112"]))
    );

    let look = c.ok("GET", "/api/v2/address-use/look", None).await?;
    let kinds: Vec<_> = look
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| l["kind"].clone())
        .collect();
    assert_eq!(kinds, [json!("twice"), json!("dns")]);
    assert_eq!(look[0]["address"]["address"], "10.20.50.77");
    Ok(db.drop_db().await?)
}

/// A router has an address in every subnet, and often one name for all.
#[tokio::test]
async fn a_name_that_stays_on_the_device_is_fine() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let (o, at) = (p.office, now());
    knows(&db, &p, &[(o, "10.20.50.30", 3)], at - 60).await?;
    let mut conn = db.store.pool().acquire().await?;
    for (address, there) in [
        // Another address of the firewall, and the one that Sentinel asks.
        ("10.20.50.1", "10.20.60.1"),
        ("10.20.60.1", "10.20.0.1"),
        // The firewall's address, but this is somebody else.
        ("10.20.50.30", "10.20.60.1"),
        // The firewall's name leads to another host.
        ("10.20.0.1", "10.20.60.9"),
    ] {
        let there = [there.to_owned()];
        sentinel_store::connected::named(&mut conn, address, Some("fw.example.org"), None, Some(&there), at)
            .await?;
    }
    let left: Vec<String> = store::elsewhere(&mut conn)
        .await?
        .into_iter()
        .map(|e| e.address.to_string())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&"10.20.50.30".to_owned()) && left.contains(&"10.20.0.1".to_owned()));
    drop(conn);

    let all = c.ok("GET", "/api/v2/address-use", None).await?;
    assert_eq!(of(&all, "10.20.50.0/24")["dns"], 1);
    assert_eq!(of(&all, "10.20.60.0/24")["dns"], 0);
    let look = c.ok("GET", "/api/v2/address-use/look", None).await?;
    assert_eq!(look.as_array().map(Vec::len), Some(1), "{look}");
    assert_eq!(look[0]["address"]["address"], "10.20.50.30");
    Ok(db.drop_db().await?)
}

/// Names that nobody has to clean up: shared ones, those of phones and of
/// devices with two connections, and one that leads to the server itself.
#[tokio::test]
async fn names_that_are_only_noise() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let (o, at) = (p.office, now());
    // 41 had .40 before; now it is at .41 and somebody else at .40.
    knows(&db, &p, &[(o, "10.20.50.40", 41)], at - 7200).await?;
    knows(
        &db,
        &p,
        &[
            (o, "10.20.50.40", 40),
            (o, "10.20.50.41", 41),
            (o, "10.20.50.42", 42),
            (o, "10.20.50.43", 43),
            (o, "10.20.50.44", 44),
        ],
        at - 60,
    )
    .await?;
    sqlx::query("UPDATE arp_stays SET mac = '8a:00:5e:00:53:44' WHERE address = '10.20.50.44'")
        .execute(db.store.pool())
        .await?;
    let mut conn = db.store.pool().acquire().await?;
    for (address, name, there) in [
        ("10.20.50.40", "pc-41.example.org", "10.20.50.41"),
        ("10.20.50.41", "pc-41.example.org", "10.20.50.41"),
        // Wired and Wi-Fi.
        ("10.20.50.42", "laptop-7.example.org", "10.20.50.43"),
        ("10.20.50.43", "laptop-7.example.org", "10.20.50.43"),
        ("10.20.50.44", "tablet.example.org", "10.20.50.99"),
        ("10.20.50.50", "phone.example.org", "10.20.50.99"),
        ("10.20.50.51", "Phone.example.org", "10.20.50.99"),
        ("10.20.50.52", "phone.example.org", "10.20.50.99"),
        ("10.20.50.60", "monitor.example.org", "127.0.1.1"),
        ("10.20.50.61", "old-pc.example.org", "10.20.50.98"),
    ] {
        let there = [there.to_owned()];
        sentinel_store::connected::named(&mut conn, address, Some(name), None, Some(&there), at).await?;
    }
    let mut left: Vec<String> = store::elsewhere(&mut conn)
        .await?
        .into_iter()
        .map(|e| e.address.to_string())
        .collect();
    left.sort();
    assert_eq!(left, ["10.20.50.40", "10.20.50.61"]);
    drop(conn);
    Ok(db.drop_db().await?)
}

/// `br50` is VLAN 50 on a UniFi gateway, and only there.
#[tokio::test]
async fn bridges_of_a_unifi_gateway() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    sqlx::query("UPDATE interfaces SET name = CASE id WHEN $1 THEN 'br50' ELSE 'br0' END WHERE host_id = $2")
        .bind(p.office)
        .bind(p.fw)
        .execute(db.store.pool())
        .await?;
    for (profile, vlan, from) in [
        ("generic", json!(null), json!(null)),
        ("unifi-console", json!(null), json!(null)),
        ("unifi-gateway", json!(50), json!("port")),
    ] {
        sqlx::query(
            "INSERT INTO snmp_devices (host_id, profile) VALUES ($1, $2)
             ON CONFLICT (host_id) DO UPDATE SET profile = excluded.profile",
        )
        .bind(p.fw)
        .bind(profile)
        .execute(db.store.pool())
        .await?;
        let all = c.ok("GET", "/api/v2/address-use", None).await?;
        let office = of(&all, "10.20.50.0/24");
        assert_eq!(
            (&office["vlan"], &office["vlan_from"]),
            (&vlan, &from),
            "{profile}"
        );
        // The default network has no number.
        assert_eq!(of(&all, "10.20.60.0/24")["vlan"], json!(null), "{profile}");
    }
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn what_people_write_down() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let used = [(p.office, "10.20.50.60", 1), (p.office, "10.20.50.61", 2)];
    knows(&db, &p, &used, now() - 60).await?;
    let url = "/api/v2/address-use/subnet";

    // Whoever hands them out can run out of them.
    let body = json!({"network": "10.20.50.0/24", "name": "Clerks", "vlan": 51, "folder_id": p.annex,
                      "dhcp_first": "10.20.50.60", "dhcp_last": "10.20.50.61"});
    c.ok("PUT", url, Some(body)).await?;
    let all = c.ok("GET", "/api/v2/address-use", None).await?;
    let office = of(&all, "10.20.50.0/24");
    assert_eq!(
        (&office["name"], &office["named"]),
        (&json!("Clerks"), &json!(true))
    );
    assert_eq!(
        (&office["vlan"], &office["vlan_from"]),
        (&json!(51), &json!("person"))
    );
    assert_eq!(
        (&office["folder"], &office["folder_set"]),
        (&json!("Annex"), &json!(true))
    );
    assert_eq!(
        (&office["dhcp"]["used"], &office["dhcp"]["nearly_full"]),
        (&json!(2), &json!(true))
    );
    let look = c.ok("GET", "/api/v2/address-use/look", None).await?;
    assert_eq!(
        (&look[0]["kind"], &look[0]["dhcp"]["size"]),
        (&json!("dhcp"), &json!(2))
    );

    // One that no router tells of: its site is the one with that network.
    c.ok("PUT", url, Some(json!({"network": "10.20.90.7/23"})))
        .await?;
    let all = c.ok("GET", "/api/v2/address-use", None).await?;
    let new = of(&all, "10.20.90.0/23");
    assert_eq!(
        (&new["folder"], &new["routers"], &new["size"]),
        (&json!("Annex"), &json!([]), &json!(510))
    );
    let one = c
        .ok(
            "GET",
            "/api/v2/address-use/subnet?network=10.20.90.0/23&part=10.20.91.4",
            None,
        )
        .await?;
    assert_eq!(
        (&one["part"], one["parts"].as_array().map(Vec::len)),
        (&json!("10.20.91.0"), Some(2))
    );

    for (body, field) in [
        (json!({"network": "10.20.50"}), "network"),
        (json!({"network": "10.20.50.0/31"}), "network"),
        (json!({"network": "10.0.0.0/7"}), "network"),
        (json!({"network": "10.20.50.0/24", "vlan": 5000}), "vlan"),
        (
            json!({"network": "10.20.50.0/24", "folder_id": 9999}),
            "folder_id",
        ),
        (
            json!({"network": "10.20.50.0/24", "dhcp_first": "10.20.50.9"}),
            "dhcp_last",
        ),
        (
            json!({"network": "10.20.50.0/24", "dhcp_first": "10.20.51.9", "dhcp_last": "10.20.50.9"}),
            "dhcp_first",
        ),
        (
            json!({"network": "10.20.50.0/24", "dhcp_first": "10.20.50.9", "dhcp_last": "10.20.50.8"}),
            "dhcp_last",
        ),
    ] {
        let r = c.send("PUT", url, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(
            r.body.to_string().contains(&format!("\"{field}\"")),
            "{field}: {}",
            r.body
        );
    }

    // Only the Annex: the router and its addresses are not theirs to see.
    for sql in [
        "WITH r AS (INSERT INTO roles (name) VALUES ('Site admin') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere)
                    SELECT id, '{inventory.edit}', true FROM r)
         UPDATE user_roles SET role_id = (SELECT id FROM r)",
        "INSERT INTO user_scopes (user_id, folder_id) SELECT u.id, f.id FROM users u, folders f WHERE f.name = 'Annex'",
    ] {
        sqlx::query(sql).execute(db.store.pool()).await?;
    }
    let all = c.ok("GET", "/api/v2/address-use", None).await?;
    let networks: Vec<_> = all
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| s["network"].clone())
        .collect();
    assert_eq!(networks, [json!("10.20.50.0/24"), json!("10.20.90.0/23")]);
    assert_eq!((&all[0]["routers"], &all[0]["used"]), (&json!([]), &json!(0)));
    let r = c
        .send("GET", "/api/v2/address-use/subnet?network=10.20.60.0/24", None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c
        .send(
            "PUT",
            url,
            Some(json!({"network": "10.20.99.0/24", "folder_id": p.hq})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send("PUT", url, Some(json!({"network": "10.20.99.0/24"})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    c.ok("DELETE", "/api/v2/address-use/subnet?network=10.20.90.0/23", None)
        .await?;
    let r = c
        .send("DELETE", "/api/v2/address-use/subnet?network=10.20.90.0/23", None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    sqlx::query("UPDATE role_grants SET permissions = '{tools.use}' WHERE '{inventory.edit}' <@ permissions")
        .execute(db.store.pool())
        .await?;
    let r = c
        .send("PUT", url, Some(json!({"network": "10.20.50.0/24"})))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(db.drop_db().await?)
}
