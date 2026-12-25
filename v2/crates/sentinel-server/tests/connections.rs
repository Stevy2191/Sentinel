//! What is connected to what (phase 4, B), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and simulated devices.

use std::time::Duration;

use anyhow::Result;
use sentinel_server::devices::ports;
use sentinel_server::devices::tables::{self, Ask};
use sentinel_simdevice::{Access, Cell, Device, Serving, Value, serve};
use sentinel_snmp::{Login, Oid, Snmp};
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::interfaces::{Kind, Seen};
use sentinel_store::testing::TestDb;
use serde_json::json;

const BRIDGE_PORT: &str = "1.3.6.1.2.1.17.1.4.1.2";
const BY_VLAN: &str = "1.3.6.1.2.1.17.7.1.2.2.1.2";
const TABLE_OF_VLAN: &str = "1.3.6.1.2.1.17.7.1.4.2.1.3";
const PLAIN: &str = "1.3.6.1.2.1.17.4.3.1.2";
const CISCO_VLAN: &str = "1.3.6.1.4.1.9.9.46.1.3.1.1.2.1";
const ARP: &str = "1.3.6.1.2.1.4.35.1.4";
const OLD_ARP: &str = "1.3.6.1.2.1.4.22.1.2";
const T0: i64 = 1_800_000_000;

async fn host(db: &TestDb, name: &str, address: &str) -> Result<i64> {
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
    Ok(hosts::insert(&mut conn, 1, &fields).await?)
}

/// Ports `0/1` to `0/n` with the numbers 1 to n; their MAC addresses are
/// `02:00:00:aa:<host>:<port>`.
async fn with_ports(db: &TestDb, host: i64, n: i64) -> Result<Vec<i64>> {
    let seen = (1..=n)
        .map(|i| Seen {
            key: format!("0/{i}"),
            name: format!("0/{i}"),
            mac: Some(format!("02:00:00:aa:{host:02x}:{i:02x}")),
            if_index: i,
            admin_status: "up".to_owned(),
            oper_status: "up".to_owned(),
            kind: Kind::Physical,
            ..Seen::default()
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    let ids = ports::sync(&mut tx, host, seen, true, T0).await?;
    tx.commit().await?;
    Ok((1..=n).filter_map(|i| ids.get(&i).copied()).collect())
}

fn set(d: &Device, oid: &str, v: i32) {
    d.set(oid, Cell::Fixed(Value::Integer(v))).expect("an OID");
}

fn station(n: u8) -> Cell {
    Cell::Fixed(Value::OctetString(vec![2, 0, 0, 0, 0, n].into()))
}

struct Sim {
    served: Serving,
    ask: Ask,
}

async fn sim() -> Result<Sim> {
    let served = serve(
        "127.0.0.1:0".parse()?,
        Device::from_text("1.3.6.1.2.1.1.5.0|4|sw")?,
        Access::community("ro"),
    )
    .await?;
    let ask = Ask {
        snmp: Snmp::default(),
        to: served.addr,
        login: Login::v2c("ro"),
    };
    Ok(Sim { served, ask })
}

/// Port, VLAN, last number of the station, and from when to when in minutes.
async fn stays(db: &TestDb) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT i.name || ' ' || s.vlan || ' ' || right(s.mac::TEXT, 2) || ' '
                || (extract(epoch FROM s.since)::BIGINT - $1) / 60 || '-'
                || coalesce(((extract(epoch FROM s.until)::BIGINT - $1) / 60)::TEXT, '')
         FROM mac_stays s JOIN interfaces i ON i.id = s.interface_id ORDER BY s.mac, s.since, s.vlan",
    )
    .bind(T0)
    .fetch_all(db.store.pool())
    .await?)
}

async fn addresses(db: &TestDb) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(i.name, '?') || ' ' || host(a.address) || ' ' || right(a.mac::TEXT, 2)
                || CASE WHEN a.until IS NULL THEN '' ELSE ' gone' END
         FROM arp_stays a LEFT JOIN interfaces i ON i.id = a.interface_id ORDER BY a.address, a.since",
    )
    .fetch_all(db.store.pool())
    .await?)
}

#[tokio::test]
async fn a_station_has_a_history() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let sw = host(&db, "sw-01", "10.20.0.1").await?;
    with_ports(&db, sw, 5).await?;
    let sim = sim().await?;
    let d = &sim.served.device;
    // The bridge numbers its ports from 11, and VLAN 30 is table 3.
    for p in 1..=5 {
        set(d, &format!("{BRIDGE_PORT}.{}", 10 + p), p);
    }
    set(d, &format!("{TABLE_OF_VLAN}.0.30"), 3);
    // Two VLANs share table 4: nobody can say which it was.
    set(d, &format!("{TABLE_OF_VLAN}.0.40"), 4);
    set(d, &format!("{TABLE_OF_VLAN}.0.41"), 4);
    set(d, &format!("{BY_VLAN}.3.2.0.0.0.0.1"), 11);
    set(d, &format!("{BY_VLAN}.3.2.0.0.0.0.2"), 12);
    set(d, &format!("{BY_VLAN}.4.2.0.0.0.0.3"), 13);
    // Itself, a port nobody knows, port 0, and one for many.
    set(d, &format!("{BY_VLAN}.3.2.0.0.170.{sw}.1"), 11);
    set(d, &format!("{BY_VLAN}.3.2.0.0.0.0.9"), 99);
    set(d, &format!("{BY_VLAN}.3.2.0.0.0.0.10"), 0);
    set(d, &format!("{BY_VLAN}.3.1.0.94.0.0.1"), 11);
    let read = async |minute: i64| tables::read(&db.store, sw, &sim.ask, T0 + minute * 60).await;
    assert!(read(0).await?);
    assert_eq!(stays(&db).await?, ["0/1 30 01 0-", "0/2 30 02 0-", "0/3 0 03 0-"]);

    // The same again writes no rows.
    let rows = "SELECT string_agg(xmin::TEXT, ',' ORDER BY id) FROM mac_stays";
    let before: String = sqlx::query_scalar(rows).fetch_one(db.store.pool()).await?;
    read(5).await?;
    let after: String = sqlx::query_scalar(rows).fetch_one(db.store.pool()).await?;
    assert_eq!(before, after);

    // One moves to another port, one is quiet for a while.
    set(d, &format!("{BY_VLAN}.3.2.0.0.0.0.1"), 15);
    let quiet = Oid::parse(&format!("{BY_VLAN}.4.2.0.0.0.0.3"))?;
    d.change(|t| drop(t.remove(&quiet)));
    read(10).await?;
    assert_eq!(
        stays(&db).await?,
        ["0/1 30 01 0-5", "0/5 30 01 10-", "0/2 30 02 0-", "0/3 0 03 0-5"]
    );
    set(d, &quiet.to_string(), 13);
    read(15).await?;
    assert_eq!(stays(&db).await?[3], "0/3 0 03 0-", "it never left");
    // After two days it is another stay.
    d.change(|t| drop(t.remove(&quiet)));
    read(20).await?;
    set(d, &quiet.to_string(), 13);
    read(3000).await?;
    assert_eq!(stays(&db).await?[3..], ["0/3 0 03 0-15", "0/3 0 03 3000-"]);

    // A table that does not end, or silence, takes nothing away.
    let first = Oid::parse(&format!("{BY_VLAN}.3.2.0.0.0.0.1"))?;
    d.quirks(|q| q.loops_at = Some(first.clone()));
    read(3005).await?;
    d.quirks(|q| {
        q.loops_at = None;
        q.silent = true;
    });
    assert!(read(3010).await.is_err());
    let open = "SELECT count(*) FROM mac_stays WHERE until IS NULL";
    assert_eq!(
        sqlx::query_scalar::<_, i64>(open)
            .fetch_one(db.store.pool())
            .await?,
        3
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_cisco_switch_is_asked_for_each_vlan() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let sw = host(&db, "sw-01", "10.20.0.1").await?;
    with_ports(&db, sw, 5).await?;
    let sim = sim().await?;
    let d = &sim.served.device;
    for vlan in [1, 20, 30] {
        set(d, &format!("{CISCO_VLAN}.{vlan}"), 1);
    }
    // Not in use, and for Token Ring.
    set(d, &format!("{CISCO_VLAN}.40"), 2);
    set(d, &format!("{CISCO_VLAN}.1003"), 1);
    // Without a VLAN it tells of VLAN 1 only.
    set(d, &format!("{BRIDGE_PORT}.3"), 3);
    set(d, &format!("{PLAIN}.2.0.0.0.0.4"), 3);
    let vlan = |rows: &[(u8, i32, i32)]| -> sentinel_simdevice::Tree {
        let mut t = sentinel_simdevice::Tree::new();
        for (mac, bridge, port) in rows {
            let oid = |s: String| Oid::parse(&s).expect("an OID");
            let int = |n: i32| Cell::Fixed(Value::Integer(n));
            t.insert(oid(format!("{PLAIN}.2.0.0.0.0.{mac}")), int(*bridge));
            t.insert(oid(format!("{BRIDGE_PORT}.{bridge}")), int(*port));
        }
        t
    };
    d.context("vlan-1", vlan(&[(1, 3, 3)]));
    d.context("vlan-20", vlan(&[(2, 7, 5), (3, 8, 4)]));
    d.context("vlan-30", vlan(&[]));
    let read = async |minute: i64| tables::read(&db.store, sw, &sim.ask, T0 + minute * 60).await;
    assert!(read(0).await?);
    let all = ["0/3 1 01 0-", "0/5 20 02 0-", "0/4 20 03 0-"];
    assert_eq!(stays(&db).await?, all);

    // VLAN 20 cannot be read this time: what was there stays.
    d.context("vlan-1", vlan(&[(5, 3, 3)]));
    d.quirks(|q| q.deaf_to = vec!["vlan-20".to_owned()]);
    read(5).await?;
    assert_eq!(
        stays(&db).await?,
        ["0/3 1 01 0-0", "0/5 20 02 0-", "0/4 20 03 0-", "0/3 1 05 5-"]
    );
    // VLAN 20 is empty now, which it says.
    d.quirks(|q| q.deaf_to.clear());
    d.context("vlan-20", vlan(&[]));
    read(10).await?;
    assert_eq!(
        stays(&db).await?,
        ["0/3 1 01 0-0", "0/5 20 02 0-0", "0/4 20 03 0-0", "0/3 1 05 5-"]
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_router_tells_the_addresses() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let rt = host(&db, "rt-01", "10.20.0.1").await?;
    with_ports(&db, rt, 3).await?;
    let sim = sim().await?;
    let d = &sim.served.device;
    d.set(&format!("{OLD_ARP}.2.10.20.0.7"), station(7))?;
    let read = async |minute: i64| tables::read(&db.store, rt, &sim.ask, T0 + minute * 60).await;
    assert!(read(0).await?);
    assert_eq!(addresses(&db).await?, ["0/2 10.20.0.7 07"]);

    // The newer table counts when there is one.
    for (row, n) in [
        ("2.1.4.10.20.0.7", 7),
        ("3.1.4.10.20.0.8", 8),
        ("9.1.4.10.20.0.9", 9),
        ("2.2.16.32.1.13.184.0.0.0.0.0.0.0.0.0.0.0.7", 7),
        ("2.2.16.254.128.0.0.0.0.0.0.0.0.0.0.0.0.0.7", 7),
        ("2.1.4.224.0.0.5", 5),
    ] {
        d.set(&format!("{ARP}.{row}"), station(n))?;
    }
    // Asked for and not answered.
    d.set(
        &format!("{ARP}.2.1.4.10.20.0.99"),
        Cell::Fixed(Value::OctetString(vec![0; 6].into())),
    )?;
    read(5).await?;
    let all = [
        "0/2 10.20.0.7 07",
        "0/3 10.20.0.8 08",
        "? 10.20.0.9 09",
        "0/2 2001:db8::7 07",
    ];
    assert_eq!(addresses(&db).await?, all);

    // Another station has the address now.
    d.set(&format!("{ARP}.3.1.4.10.20.0.8"), station(18))?;
    read(10).await?;
    assert_eq!(
        addresses(&db).await?[1..3],
        ["0/3 10.20.0.8 08 gone", "0/3 10.20.0.8 12"]
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn others_get_their_turn_while_a_long_table_is_read() -> Result<()> {
    let sim = sim().await?;
    let d = &sim.served.device;
    d.change(|t| {
        for n in 0..5_000_u32 {
            let row = format!("{BY_VLAN}.1.2.0.0.0.{}.{}", n / 256, n % 256);
            t.insert(Oid::parse(&row).expect("an OID"), Cell::Fixed(Value::Integer(1)));
        }
    });
    // 200 answers of 25 rows, 30 ms each: twice as long as a piece.
    d.quirks(|q| q.delay = Duration::from_millis(30));
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let sw = host(&db, "sw-01", "10.20.0.1").await?;
    with_ports(&db, sw, 1).await?;
    let poll = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let started = std::time::Instant::now();
        let mut d = sim
            .ask
            .snmp
            .device(sim.ask.to, &sim.ask.login, Default::default())
            .await?;
        d.hello().await?;
        Ok::<_, anyhow::Error>(started.elapsed())
    };
    let (read, waited) = tokio::join!(tables::read(&db.store, sw, &sim.ask, T0), poll);
    assert!(read?);
    assert!(waited? < Duration::from_secs(4));
    assert_eq!(stays(&db).await?.len(), 5_000);
    Ok(db.drop_db().await?)
}
