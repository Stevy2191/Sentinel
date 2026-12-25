//! Find a device (phase 4, F1), against a test database (they skip without
//! one; see `scripts/test-db.sh`).

use std::collections::HashSet;

use anyhow::{Context, Result};
use sentinel_server::access::Scope;
use sentinel_server::api::find::{self, FoundDetails, FoundDevice};
use sentinel_server::devices::ports;
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::interfaces::{Kind, Seen};
use sentinel_store::neighbors::{self, Heard};
use sentinel_store::stations::{self, HasAddress, OnPort, Whole};
use sentinel_store::testing::TestDb;
use serde_json::json;

const T0: i64 = 1_800_000_000;
const DAY: i64 = 86_400;
const PC: &str = "3c:22:fb:9a:10:4e";

async fn host(db: &TestDb, folder: i64, name: &str, address: &str) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    let fields = HostFields {
        kind: "network",
        name,
        dns_name: None,
        address: Some(format!("{address}/32").parse()?),
        addresses: &[],
        check_mode: "none",
        check_port: None,
        check_target: "address",
        notes: "",
        links: &json!([]),
    };
    Ok(hosts::insert(&mut conn, folder, &fields).await?)
}

/// Ports `0/1` to `0/n`.
async fn with_ports(db: &TestDb, host: i64, n: i64) -> Result<Vec<i64>> {
    let seen = (1..=n)
        .map(|i| Seen {
            key: format!("0/{i}"),
            name: format!("0/{i}"),
            mac: Some(format!("02:00:00:aa:{host:02x}:{i:02x}")),
            if_index: i,
            admin_status: "up".to_owned(),
            oper_status: "up".to_owned(),
            speed_bps: Some(1_000_000_000),
            kind: Kind::Physical,
            ..Seen::default()
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    let ids = ports::sync(&mut tx, host, seen, true, T0).await?;
    tx.commit().await?;
    Ok((1..=n).filter_map(|i| ids.get(&i).copied()).collect())
}

/// The whole MAC table of a switch.
async fn has(db: &TestDb, switch: i64, all: &[(i64, &str)], at: i64) -> Result<()> {
    let all: Vec<OnPort> = all
        .iter()
        .map(|(port, mac)| OnPort {
            interface_id: *port,
            vlan: 20,
            mac: (*mac).to_owned(),
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    stations::sync_macs(&mut tx, switch, &all, &Whole::All, at).await?;
    tx.commit().await?;
    Ok(())
}

/// The whole ARP table of a router.
async fn knows(db: &TestDb, router: i64, port: i64, all: &[(&str, &str)], at: i64) -> Result<()> {
    let all: Vec<HasAddress> = all
        .iter()
        .map(|(address, mac)| HasAddress {
            interface_id: Some(port),
            address: (*address).to_owned(),
            mac: (*mac).to_owned(),
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    stations::sync_arp(&mut tx, router, &all, true, at).await?;
    tx.commit().await?;
    Ok(())
}

/// Two devices on one cable that both say so.
async fn linked(db: &TestDb, ends: [(i64, i64); 2], at: i64) -> Result<()> {
    for [(host, port), (peer, peer_port)] in [ends, [ends[1], ends[0]]] {
        let mut tx = db.store.pool().begin().await?;
        let mut all = neighbors::list(&mut tx, host)
            .await?
            .into_iter()
            .filter_map(|n| {
                Some(Heard {
                    interface_id: n.interface_id,
                    protocol: n.protocol,
                    key: n.key,
                    kind: n.kind,
                    peer_id: Some(n.peer_id?),
                    peer_port_id: n.peer_port_id,
                    ..Heard::default()
                })
            })
            .collect::<Vec<_>>();
        all.push(Heard {
            interface_id: Some(port),
            protocol: "lldp".to_owned(),
            key: format!("host {peer}"),
            kind: "switch".to_owned(),
            peer_id: Some(peer),
            peer_port_id: Some(peer_port),
            ..Heard::default()
        });
        neighbors::sync(&mut tx, host, &all, true, at).await?;
        tx.commit().await?;
    }
    sentinel_server::connections::work_out(&db.store, at).await?;
    Ok(())
}

struct Net {
    db: TestDb,
    fw: i64,
    core: i64,
    sw: i64,
    annex: i64,
    c: Vec<i64>,
    s: Vec<i64>,
    a: Vec<i64>,
    f: Vec<i64>,
    /// The folder of the switch in the annex.
    folder: i64,
}

/// A firewall, a core switch and two others on it.
async fn net() -> Result<Option<Net>> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(None);
    };
    let folder: i64 =
        sqlx::query_scalar("INSERT INTO folders (parent_id, name) VALUES (1, 'Annex') RETURNING id")
            .fetch_one(db.store.pool())
            .await?;
    let fw = host(&db, 1, "fw-01", "10.20.0.1").await?;
    let core = host(&db, 1, "core-sw-01", "10.20.0.2").await?;
    let sw = host(&db, 1, "sw-01", "10.20.0.3").await?;
    let annex = host(&db, folder, "annex-sw-01", "10.20.0.4").await?;
    let f = with_ports(&db, fw, 2).await?;
    let c = with_ports(&db, core, 4).await?;
    let s = with_ports(&db, sw, 4).await?;
    let a = with_ports(&db, annex, 4).await?;
    linked(&db, [(fw, f[0]), (core, c[0])], T0).await?;
    linked(&db, [(core, c[1]), (sw, s[3])], T0).await?;
    linked(&db, [(core, c[2]), (annex, a[3])], T0).await?;
    Ok(Some(Net {
        db,
        fw,
        core,
        sw,
        annex,
        c,
        s,
        a,
        f,
        folder,
    }))
}

fn line(d: &FoundDevice) -> String {
    let place = d.place.as_ref();
    let words = [
        d.mac.clone().unwrap_or_else(|| "-".to_owned()),
        d.host.as_ref().map(|h| h.name.clone()).unwrap_or_default(),
        d.addresses.first().map(|a| a.address.clone()).unwrap_or_default(),
        place
            .and_then(|p| Some(p.on.as_ref()?.name.clone()))
            .unwrap_or_default(),
        place
            .and_then(|p| Some(p.port.as_ref()?.name.clone()))
            .unwrap_or_default(),
        place.map(|p| p.how.clone()).unwrap_or_default(),
    ];
    words
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Net {
    async fn find(&self, text: &str, scope: &Scope, at: i64) -> Result<Vec<String>> {
        let mut conn = self.db.store.pool().acquire().await?;
        let found = find::devices(&mut conn, text, scope, at).await?;
        assert!(!found.more);
        Ok(found.devices.iter().map(line).collect())
    }

    async fn about(&self, mac: &str, at: i64) -> Result<Option<FoundDetails>> {
        let mut conn = self.db.store.pool().acquire().await?;
        Ok(find::about(&mut conn, mac, &Scope::All, at).await?)
    }
}

#[tokio::test]
async fn by_anything_that_is_known_of_it() -> Result<()> {
    let Some(n) = net().await? else {
        return Ok(());
    };
    let phone = "02:00:00:00:00:07";
    has(&n.db, n.core, &[(n.c[1], PC), (n.c[1], phone)], T0).await?;
    has(&n.db, n.sw, &[(n.s[0], PC), (n.s[1], phone)], T0).await?;
    knows(
        &n.db,
        n.fw,
        n.f[0],
        &[
            ("10.20.50.77", PC),
            ("10.20.50.7", phone),
            ("10.20.50.70", "02:00:00:00:00:08"),
        ],
        T0,
    )
    .await?;
    let mut conn = n.db.store.pool().acquire().await?;
    sentinel_store::connected::named(
        &mut conn,
        "10.20.50.77",
        Some("PC-Front_Desk.example.org"),
        None,
        None,
        T0,
    )
    .await?;
    sqlx::query(
        r#"INSERT INTO host_inventory (host_id, item, facts, first_seen) VALUES ($1, 'device', '{"serial": "FOC1234X"}', now())"#,
    )
    .bind(n.annex)
    .execute(&mut *conn)
    .await?;
    drop(conn);

    let pc = format!("{PC} 10.20.50.77 sw-01 0/1 port");
    for text in [
        "3C22.FB9A.104E",
        "104e",
        "3c-22-fb",
        "10.20.50.77",
        "pc-front_desk",
        "FRONT_",
        "apple",
    ] {
        assert_eq!(
            n.find(text, &Scope::All, T0).await?,
            std::slice::from_ref(&pc),
            "{text}"
        );
    }
    // Not 10.20.50.77 and .70, and a sign that means something to a database.
    assert_eq!(
        n.find("10.20.50.7", &Scope::All, T0).await?,
        [format!("{phone} 10.20.50.7 sw-01 0/2 port")]
    );
    assert_eq!(n.find("10.20.50.", &Scope::All, T0).await?.len(), 3);
    assert_eq!(n.find("front%", &Scope::All, T0).await?, Vec::<String>::new());
    // One that only the firewall knows, and a host that nothing has seen.
    assert_eq!(
        n.find("020000000008", &Scope::All, T0).await?,
        ["02:00:00:00:00:08 10.20.50.70 fw-01 0/1 arp"]
    );
    assert_eq!(
        n.find("foc1234", &Scope::All, T0).await?,
        ["- annex-sw-01 10.20.0.4"]
    );
    // A host by its name, once a switch has seen it.
    let its = format!("02:00:00:aa:{:02x}:01", n.annex);
    has(&n.db, n.core, &[(n.c[2], &its), (n.c[1], PC)], T0 + 60).await?;
    assert_eq!(
        n.find("annex-sw", &Scope::All, T0 + 60).await?,
        [format!("{its} annex-sw-01 core-sw-01 0/3 port")]
    );
    Ok(n.db.drop_db().await?)
}

#[tokio::test]
async fn only_what_a_person_may_see() -> Result<()> {
    let Some(n) = net().await? else {
        return Ok(());
    };
    has(&n.db, n.core, &[(n.c[2], PC)], T0).await?;
    has(&n.db, n.annex, &[(n.a[0], PC)], T0).await?;
    let only = |folder: i64| Scope::Folders {
        roots: vec![folder],
        visible: HashSet::from([folder]),
    };
    let here = only(n.folder);
    assert_eq!(
        n.find("104e", &here, T0).await?,
        [format!("{PC} annex-sw-01 0/1 port")]
    );
    assert_eq!(n.find("core-sw-01", &here, T0).await?, Vec::<String>::new());
    let mut conn = n.db.store.pool().acquire().await?;
    let d = find::about(&mut conn, PC, &here, T0).await?.context("found")?;
    // The core is on the way, but not which device it is.
    assert_eq!(d.way.len(), 2);
    assert!(d.way[0].host.is_none() && d.way[0].port.is_none());
    // It moves to a switch elsewhere: that is all there is to say.
    has(&n.db, n.annex, &[], T0 + 3600).await?;
    has(&n.db, n.sw, &[(n.s[0], PC)], T0 + 3600).await?;
    has(&n.db, n.core, &[(n.c[1], PC)], T0 + 3600).await?;
    assert_eq!(n.find("104e", &here, T0 + 3600).await?, [format!("{PC} port")]);
    // Nobody in a folder that has nothing sees it.
    assert_eq!(n.find("104e", &only(-1), T0).await?, Vec::<String>::new());
    assert!(find::about(&mut conn, PC, &only(-1), T0).await?.is_none());
    drop(conn);
    Ok(n.db.drop_db().await?)
}

#[tokio::test]
async fn where_it_was_and_the_way_to_it() -> Result<()> {
    let Some(n) = net().await? else {
        return Ok(());
    };
    // On sw-01 for a day, then in the annex. The core has it on an uplink
    // all the time.
    knows(&n.db, n.fw, n.f[0], &[("10.20.50.77", PC)], T0).await?;
    has(&n.db, n.core, &[(n.c[1], PC)], T0).await?;
    has(&n.db, n.sw, &[(n.s[0], PC)], T0 + 100).await?;
    has(&n.db, n.sw, &[(n.s[0], PC)], T0 + DAY).await?;
    has(&n.db, n.core, &[(n.c[2], PC)], T0 + DAY + 100).await?;
    has(&n.db, n.sw, &[], T0 + DAY + 300).await?;
    has(&n.db, n.annex, &[(n.a[1], PC)], T0 + DAY + 400).await?;
    knows(&n.db, n.fw, n.f[0], &[("10.20.50.77", PC)], T0 + DAY).await?;
    knows(&n.db, n.fw, n.f[0], &[("10.20.60.5", PC)], T0 + DAY + 400).await?;
    let d = n.about(PC, T0 + DAY + 500).await?.context("found")?;
    let been: Vec<String> = d
        .been
        .iter()
        .map(|b| {
            format!(
                "{} {} {:?} {}-{} {}",
                b.on.as_ref().map_or("", |h| h.name.as_str()),
                b.port.as_ref().map_or("", |p| p.name.as_str()),
                b.vlans,
                b.from - T0,
                b.to.map_or(String::new(), |t| (t - T0).to_string()),
                b.addresses.join(" ")
            )
        })
        .collect();
    assert_eq!(
        been,
        [
            format!("annex-sw-01 0/2 [20] {}- 10.20.60.5", DAY + 400),
            format!("sw-01 0/1 [20] 100-{DAY} 10.20.50.77"),
        ]
    );
    let way: Vec<String> = d
        .way
        .iter()
        .map(|w| {
            format!(
                "{} {}",
                w.host.as_ref().map_or("", |h| h.name.as_str()),
                w.port.as_ref().map_or("", |p| p.name.as_str())
            )
        })
        .collect();
    assert_eq!(way, ["fw-01 0/1", "core-sw-01 0/3", "annex-sw-01 0/2"]);
    assert_eq!(d.way[0].speed_bps, Some(1_000_000_000));
    assert!(n.about("02:00:00:00:00:99", T0).await?.is_none());
    Ok(n.db.drop_db().await?)
}

#[tokio::test]
async fn a_list() -> Result<()> {
    let Some(n) = net().await? else {
        return Ok(());
    };
    has(&n.db, n.sw, &[(n.s[0], PC), (n.s[1], "02:00:00:00:10:4e")], T0).await?;
    let mut conn = n.db.store.pool().acquire().await?;
    let all = find::lines(
        &mut conn,
        &["3c22fb9a104e", "nobody", "104e", "fw-01", "fw"],
        &Scope::All,
        T0,
    )
    .await?;
    let all: Vec<String> = all
        .iter()
        .map(|l| {
            format!(
                "{}: {} +{}",
                l.asked,
                l.device.as_ref().map(line).unwrap_or_default(),
                l.others
            )
        })
        .collect();
    assert_eq!(
        all,
        [
            format!("3c22fb9a104e: {PC} sw-01 0/1 port +0"),
            "nobody:  +0".to_owned(),
            "104e: 02:00:00:00:10:4e sw-01 0/2 port +1".to_owned(),
            "fw-01: - fw-01 10.20.0.1 +0".to_owned(),
            "fw:  +0".to_owned(),
        ]
    );
    // Many at once, in a network with many stations.
    sqlx::query(
        "INSERT INTO mac_stays (host_id, interface_id, vlan, mac, since)
         SELECT $1, $2, 1, ('04:00:00:' || to_char(n / 10000, 'FM00') || ':' || to_char(n / 100 % 100, 'FM00') || ':' || to_char(n % 100, 'FM00'))::MACADDR, now()
         FROM generate_series(1, 20000) n",
    )
    .bind(n.core)
    .bind(n.c[1])
    .execute(&mut *conn)
    .await?;
    let names: Vec<String> = (0..500).map(|i| format!("pc-{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let started = std::time::Instant::now();
    find::lines(&mut conn, &names, &Scope::All, T0).await?;
    println!("a list of 500: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    find::devices(&mut conn, "0400", &Scope::All, T0).await?;
    println!("one that 20000 fit: {:?}", started.elapsed());
    assert!(started.elapsed().as_secs() < 5);
    drop(conn);
    Ok(n.db.drop_db().await?)
}
