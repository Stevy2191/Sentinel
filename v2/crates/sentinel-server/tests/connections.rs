//! What is connected to what (phase 4, B), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and simulated devices.

use std::time::Duration;

use anyhow::Result;
use sentinel_server::api::connected;
use sentinel_server::connections::parents;
use sentinel_server::devices::neighbors as find;
use sentinel_server::devices::ports;
use sentinel_server::devices::tables::{self, Ask};
use sentinel_server::maps::{View, World};
use sentinel_simdevice::{Access, Cell, Device, Serving, Value, serve};
use sentinel_snmp::{Login, Oid, Snmp};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::found_parents;
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::interfaces::{Kind, Seen};
use sentinel_store::links_between;
use sentinel_store::neighbors::{self, Heard};
use sentinel_store::stations::{self, HasAddress, OnPort, Whole};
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

/// What a device hears: its port, the other host, and that one's port.
async fn hears(db: &TestDb, host: i64, all: &[(i64, i64, Option<i64>)], at: i64) -> Result<()> {
    let all: Vec<Heard> = all
        .iter()
        .map(|(port, peer, peer_port)| Heard {
            interface_id: Some(*port),
            protocol: "lldp".to_owned(),
            key: format!("host {peer}"),
            kind: "switch".to_owned(),
            peer_id: Some(*peer),
            peer_port_id: *peer_port,
            ..Heard::default()
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    neighbors::sync(&mut tx, host, &all, true, at).await?;
    tx.commit().await?;
    Ok(())
}

async fn has(db: &TestDb, switch: i64, all: &[(i64, String)], at: i64) -> Result<()> {
    let all: Vec<OnPort> = all
        .iter()
        .map(|(port, mac)| OnPort {
            interface_id: *port,
            vlan: 1,
            mac: mac.clone(),
        })
        .collect();
    let mut tx = db.store.pool().begin().await?;
    stations::sync_macs(&mut tx, switch, &all, &Whole::All, at).await?;
    tx.commit().await?;
    Ok(())
}

/// The links after working them out, and the number of changes.
async fn links(db: &TestDb, at: i64) -> Result<(Vec<String>, i64)> {
    sentinel_server::connections::work_out(&db.store, at).await?;
    let mut conn = db.store.pool().acquire().await?;
    let port = async |id: Option<i64>| -> Result<String> {
        Ok(
            sqlx::query_scalar("SELECT coalesce((SELECT name FROM interfaces WHERE id = $1), '?')")
                .bind(id)
                .fetch_one(db.store.pool())
                .await?,
        )
    };
    let mut out = Vec::new();
    for l in links_between::list(&mut conn).await? {
        let (a, b) = (port(l.a.port_id).await?, port(l.b.port_id).await?);
        let faded = if l.faded { " faded" } else { "" };
        out.push(format!(
            "{} {a} - {} {b} {}{faded}",
            l.a.host_id,
            l.b.host_id,
            l.basis.as_str()
        ));
    }
    Ok((out, links_between::changed(&mut conn).await?))
}

#[tokio::test]
async fn links_from_neighbors_and_mac_tables() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    let sw = host(&db, "sw-01", "10.20.0.2").await?;
    let srv = host(&db, "srv-01", "10.20.0.9").await?;
    let (c, s) = (with_ports(&db, core, 4).await?, with_ports(&db, sw, 4).await?);
    assert_eq!(links(&db, T0).await?, (vec![], 0));

    hears(&db, core, &[(c[0], sw, Some(s[3]))], T0).await?;
    hears(&db, sw, &[(s[3], core, None)], T0).await?;
    // The server says nothing. Its address is known from the ARP table, and
    // the switch has that station on a port of its own.
    let server = "02:00:00:00:00:09".to_owned();
    let mut tx = db.store.pool().begin().await?;
    let arp = HasAddress {
        interface_id: Some(c[2]),
        address: "10.20.0.9".parse()?,
        mac: server.clone(),
    };
    stations::sync_arp(&mut tx, core, &[arp], true, T0).await?;
    tx.commit().await?;
    has(&db, core, &[(c[0], server.clone())], T0).await?;
    has(&db, sw, &[(s[1], server.clone())], T0).await?;
    let all = vec![
        format!("{core} 0/1 - {sw} 0/4 both_ends"),
        format!("{sw} 0/2 - {srv} ? worked_out"),
    ];
    assert_eq!(links(&db, T0 + 60).await?, (all.clone(), 2));

    // Seen again: no change for the map, though the time is written down.
    hears(&db, core, &[(c[0], sw, Some(s[3]))], T0 + 300).await?;
    hears(&db, sw, &[(s[3], core, None)], T0 + 300).await?;
    has(&db, core, &[(c[0], server.clone())], T0 + 300).await?;
    has(&db, sw, &[(s[1], server.clone())], T0 + 300).await?;
    assert_eq!(links(&db, T0 + 360).await?, (all.clone(), 2));
    let seen: i64 = sqlx::query_scalar("SELECT extract(epoch FROM min(last_seen))::BIGINT FROM links")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(seen, T0 + 300);

    // The switch is down for a month: the core hears nothing, all stays.
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status)
         VALUES ($1, '', 'DOWN', 'hard', '', '{}')",
    )
    .bind(sw)
    .execute(db.store.pool())
    .await?;
    let month = T0 + 30 * 86_400;
    for at in [T0 + 600, T0 + 86_400 * 2, month] {
        hears(&db, core, &[], at).await?;
        has(&db, core, &[], at).await?;
        assert_eq!(links(&db, at).await?, (all.clone(), 2));
    }

    // It is back and hears nothing on that port: a day later they fade, and
    // a week later they are gone.
    sqlx::query("UPDATE check_status SET state = 'UP'")
        .execute(db.store.pool())
        .await?;
    let read = async |at: i64| -> Result<(Vec<String>, i64)> {
        hears(&db, core, &[], at).await?;
        hears(&db, sw, &[], at).await?;
        has(&db, sw, &[], at).await?;
        links(&db, at).await
    };
    assert_eq!(read(month + 300).await?, (all, 2));
    let (now, n) = read(month + 300 + 86_400).await?;
    assert_eq!(n, 4);
    assert!(now.iter().all(|l| l.ends_with(" faded")), "{now:?}");
    assert_eq!(read(month + 300 + 7 * 86_400).await?, (vec![], 6));
    Ok(db.drop_db().await?)
}

/// A switch that says no more than its MAC address, and that cannot be read:
/// only the firewall knows whose address that is.
#[tokio::test]
async fn a_neighbor_is_known_by_the_address_a_router_has_for_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let fw = host(&db, "fw-01", "10.20.0.1").await?;
    let silent = host(&db, "sw-01", "10.20.0.2").await?;
    let sw = host(&db, "sw-02", "10.20.0.3").await?;
    let (f, s) = (with_ports(&db, fw, 2).await?, with_ports(&db, sw, 4).await?);
    let mac = "02:00:00:00:00:02".to_owned();
    let mut heard = Heard {
        interface_id: Some(s[3]),
        protocol: "lldp".to_owned(),
        key: mac.clone(),
        kind: "switch".to_owned(),
        ..Heard::default()
    };
    let who = async |heard: &Heard| -> Result<Option<i64>> {
        let mut conn = db.store.pool().acquire().await?;
        let [chassis, macs, addresses, names] = find::clues(std::slice::from_ref(heard));
        let ours = neighbors::candidates(&mut conn, sw, &chassis, &macs, &addresses, &names, T0).await?;
        Ok(find::host_of(heard, &ours))
    };
    assert_eq!(who(&heard).await?, None);
    // Not even a link from the MAC table: something that is no host of ours,
    // as far as anyone knows, is on that port.
    has(&db, sw, &[(s[3], mac.clone())], T0).await?;
    let mut tx = db.store.pool().begin().await?;
    neighbors::sync(&mut tx, sw, std::slice::from_ref(&heard), true, T0).await?;
    let arp = HasAddress {
        interface_id: Some(f[1]),
        address: "10.20.0.2".parse()?,
        mac,
    };
    stations::sync_arp(&mut tx, fw, &[arp], true, T0).await?;
    tx.commit().await?;
    assert_eq!(links(&db, T0).await?.0, Vec::<String>::new());

    heard.peer_id = who(&heard).await?;
    assert_eq!(heard.peer_id, Some(silent));
    let mut tx = db.store.pool().begin().await?;
    neighbors::sync(&mut tx, sw, &[heard], true, T0 + 300).await?;
    tx.commit().await?;
    assert_eq!(
        links(&db, T0 + 300).await?.0,
        [format!("{silent} ? - {sw} 0/4 one_end")]
    );
    Ok(db.drop_db().await?)
}

/// Two access points of one model have the same MAC address on their scanning
/// radio, and call that their chassis. Only one of them is a host.
#[tokio::test]
async fn an_access_point_is_not_taken_for_another_one() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    const SHARED: &str = "02:00:00:00:00:0f";
    // At HQ, where Sentinel is, and at the Annex, which no link leads to.
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    let ap = host(&db, "hq-ap-01", "10.20.0.20").await?;
    let fw = host(&db, "annex-fw-01", "10.30.0.1").await?;
    let sw = host(&db, "annex-sw-01", "10.30.0.2").await?;
    let (c, f, s) = (
        with_ports(&db, core, 2).await?,
        with_ports(&db, fw, 2).await?,
        with_ports(&db, sw, 4).await?,
    );
    let port = |n: i64, name: &str, mac: &str| Seen {
        key: name.to_owned(),
        name: name.to_owned(),
        mac: Some(mac.to_owned()),
        if_index: n,
        admin_status: "up".to_owned(),
        oper_status: "up".to_owned(),
        kind: if n == 1 { Kind::Physical } else { Kind::Virtual },
        ..Seen::default()
    };
    let own = "02:00:00:00:00:01";
    let all = vec![
        port(1, "eth0", own),
        port(2, "wifi2", SHARED),
        port(3, "wips0", SHARED),
    ];
    let mut tx = db.store.pool().begin().await?;
    ports::sync(&mut tx, ap, all, true, T0).await?;
    found_parents::set_place(&mut tx, core, "person").await?;
    tx.commit().await?;

    let known = Heard {
        interface_id: Some(c[0]),
        protocol: "lldp".to_owned(),
        key: SHARED.to_owned(),
        name: "hq-ap-01".to_owned(),
        port: own.to_owned(),
        port_label: "eth0".to_owned(),
        address: Some("10.20.0.20".to_owned()),
        kind: "access_point".to_owned(),
        ..Heard::default()
    };
    let other = Heard {
        interface_id: Some(s[2]),
        name: "annex-ap-01".to_owned(),
        port: "02:00:00:00:00:02".to_owned(),
        address: Some("10.30.0.20".to_owned()),
        ..known.clone()
    };
    let who = async |by: i64, heard: &Heard| -> Result<Option<i64>> {
        let mut conn = db.store.pool().acquire().await?;
        let [chassis, macs, addresses, names] = find::clues(std::slice::from_ref(heard));
        let ours = neighbors::candidates(&mut conn, by, &chassis, &macs, &addresses, &names, T0).await?;
        Ok(find::host_of(heard, &ours))
    };
    let waiting = async || -> Result<Vec<(i64, i64)>> {
        let mut conn = db.store.pool().acquire().await?;
        let all = found_parents::proposed(&mut conn).await?.into_iter();
        Ok(all.map(|p| (p.host_id, p.parent_id)).collect())
    };
    // The switch and the firewall of the Annex hear each other.
    let annex = async |ap: Heard, at: i64| -> Result<()> {
        hears(&db, fw, &[(f[0], sw, Some(s[0]))], at).await?;
        let up = Heard {
            interface_id: Some(s[0]),
            protocol: "lldp".to_owned(),
            key: "fw".to_owned(),
            kind: "router".to_owned(),
            peer_id: Some(fw),
            peer_port_id: Some(f[0]),
            ..Heard::default()
        };
        let mut tx = db.store.pool().begin().await?;
        neighbors::sync(&mut tx, sw, &[up, ap], true, at).await?;
        tx.commit().await?;
        Ok(())
    };

    // As it was before: the Annex hangs on an access point at HQ.
    hears(&db, core, &[(c[0], ap, None)], T0).await?;
    let taken = Heard {
        peer_id: Some(ap),
        ..other.clone()
    };
    annex(taken, T0).await?;
    let site = format!("{fw} 0/1 - {sw} 0/1 both_ends");
    let hq = format!("{core} 0/1 - {ap} ? one_end");
    let wrong = format!("{ap} ? - {sw} 0/3 one_end");
    assert_eq!(links(&db, T0).await?.0, [hq.clone(), wrong.clone(), site.clone()]);
    parents::work_out(&db.store, None, T0).await?;
    assert_eq!(waiting().await?, [(ap, core), (fw, sw), (sw, ap)]);

    // It has its own port, name and address, so it is another one.
    assert_eq!(who(core, &known).await?, Some(ap));
    assert_eq!(who(sw, &other).await?, None);
    // The link and what waited because of it go at once, and the firewall
    // is not behind its own switch.
    annex(other, T0 + 300).await?;
    let mut conn = db.store.pool().acquire().await?;
    find::recognize(&mut conn, ap).await?;
    drop(conn);
    hears(&db, core, &[(c[0], ap, None)], T0 + 300).await?;
    assert_eq!(
        links(&db, T0 + 300).await?.0,
        [hq, format!("{wrong} faded"), site]
    );
    parents::work_out(&db.store, None, T0 + 300).await?;
    assert_eq!(waiting().await?, [(ap, core)]);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_hidden_link_stays_hidden() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let a = host(&db, "sw-01", "10.20.0.1").await?;
    let b = host(&db, "sw-02", "10.20.0.2").await?;
    let (p, q) = (with_ports(&db, a, 2).await?, with_ports(&db, b, 2).await?);
    hears(&db, a, &[(p[0], b, None)], T0).await?;
    assert_eq!(links(&db, T0).await?.0, [format!("{a} 0/1 - {b} ? one_end")]);
    sqlx::query("UPDATE links SET hidden = true")
        .execute(db.store.pool())
        .await?;
    // Two at once do not make two of it.
    hears(&db, b, &[(q[1], a, Some(p[0]))], T0 + 60).await?;
    let (x, y) = tokio::join!(links(&db, T0 + 60), links(&db, T0 + 60));
    assert_eq!(x?.0, [format!("{a} 0/1 - {b} 0/2 both_ends")]);
    y?;
    let hidden: Vec<bool> = sqlx::query_scalar("SELECT hidden FROM links")
        .fetch_all(db.store.pool())
        .await?;
    assert_eq!(hidden, [true]);

    // A port that is deleted leaves the link, a host that is deleted does not.
    sqlx::query("DELETE FROM interfaces WHERE id = $1")
        .bind(q[1])
        .execute(db.store.pool())
        .await?;
    sqlx::query("DELETE FROM hosts WHERE id = $1")
        .bind(b)
        .execute(db.store.pool())
        .await?;
    assert_eq!(links(&db, T0 + 120).await?.0, Vec::<String>::new());
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn sentinel_finds_where_it_is() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    let sw = host(&db, "sw-01", "10.20.0.2").await?;
    let (c, s) = (with_ports(&db, core, 4).await?, with_ports(&db, sw, 4).await?);
    let own = Some("10.20.0.50".parse()?);
    let find = async || -> Result<Option<(i64, String)>> {
        links(&db, T0).await?;
        sentinel_server::connections::parents::work_out(&db.store, own, T0).await?;
        let mut conn = db.store.pool().acquire().await?;
        let place = sentinel_store::found_parents::place(&mut conn).await?;
        Ok(place.map(|p| (p.host_id, p.found_by)))
    };
    assert_eq!(find().await?, None);
    let me = "02:00:00:00:00:50".to_owned();
    let arp = HasAddress {
        interface_id: None,
        address: "10.20.0.50".parse()?,
        mac: me.clone(),
    };
    let mut tx = db.store.pool().begin().await?;
    stations::sync_arp(&mut tx, core, &[arp], true, T0).await?;
    tx.commit().await?;
    // As few on both ports: nobody can say which.
    has(&db, core, &[(c[0], me.clone())], T0).await?;
    has(&db, sw, &[(s[1], me.clone())], T0).await?;
    assert_eq!(find().await?, None);
    let other = "02:00:00:00:00:51".to_owned();
    has(&db, core, &[(c[0], me.clone()), (c[0], other)], T0 + 60).await?;
    assert_eq!(find().await?, Some((sw, "mac_table".to_owned())));
    // A person knows better.
    let mut conn = db.store.pool().acquire().await?;
    sentinel_store::found_parents::set_place(&mut conn, core, "person").await?;
    assert_eq!(find().await?, Some((core, "person".to_owned())));
    drop(conn);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn an_accepted_parent_stays_when_a_mac_table_points_elsewhere() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    let one = host(&db, "sw-01", "10.20.0.2").await?;
    let two = host(&db, "sw-02", "10.20.0.3").await?;
    let ups = host(&db, "ups-01", "10.20.0.9").await?;
    let (c, a, b) = (
        with_ports(&db, core, 4).await?,
        with_ports(&db, one, 4).await?,
        with_ports(&db, two, 4).await?,
    );
    let mut conn = db.store.pool().acquire().await?;
    found_parents::set_place(&mut conn, core, "person").await?;
    hears(&db, core, &[(c[0], one, Some(a[3])), (c[1], two, Some(b[3]))], T0).await?;
    hears(&db, one, &[(a[3], core, Some(c[0]))], T0).await?;
    hears(&db, two, &[(b[3], core, Some(c[1]))], T0).await?;
    let mac = "02:00:00:00:00:09".to_owned();
    let mut tx = db.store.pool().begin().await?;
    let arp = HasAddress {
        interface_id: Some(c[2]),
        address: "10.20.0.9".parse()?,
        mac: mac.clone(),
    };
    stations::sync_arp(&mut tx, core, &[arp], true, T0).await?;
    tx.commit().await?;

    // What the UPS is reached through after a round, and what waits.
    let round = async |at: i64| -> Result<(Vec<i64>, Vec<i64>)> {
        links(&db, at).await?;
        parents::work_out(&db.store, None, at).await?;
        let mut conn = db.store.pool().acquire().await?;
        let of = |all: Vec<found_parents::Pair>| -> Vec<i64> {
            let mine = all.into_iter().filter(|p| p.host_id == ups);
            mine.map(|p| p.parent_id).collect()
        };
        Ok((
            of(found_parents::all(&mut conn).await?),
            of(found_parents::proposed(&mut conn).await?),
        ))
    };
    let yes = async |parent: i64| {
        let (who, from) = (Actor::system("test"), Origin::default());
        parents::answer(&db.store, &[(ups, parent)], true, &who, &from).await
    };
    has(&db, one, &[(a[1], mac.clone())], T0).await?;
    assert_eq!(round(T0 + 60).await?, (vec![], vec![one]));
    assert_eq!(yes(one).await?, 1);
    assert_eq!(round(T0 + 120).await?, (vec![one], vec![]));

    // Only the other switch has it for a while, and then this one again.
    let hour = T0 + 3_600;
    has(&db, one, &[], hour).await?;
    has(&db, two, &[(b[1], mac.clone())], hour + 1_200).await?;
    assert_eq!(round(hour + 1_260).await?, (vec![one], vec![two]));
    has(&db, two, &[], hour + 1_500).await?;
    has(&db, one, &[(a[1], mac.clone())], hour + 3_000).await?;
    assert_eq!(round(hour + 3_060).await?, (vec![one], vec![]));

    // It did move, says a person: the new one takes the place of the old.
    has(&db, one, &[], hour + 3_300).await?;
    has(&db, two, &[(b[1], mac)], hour + 6_000).await?;
    assert_eq!(round(hour + 6_060).await?, (vec![one], vec![two]));
    assert_eq!(yes(two).await?, 1);
    assert_eq!(round(hour + 6_120).await?, (vec![two], vec![]));
    drop(conn);
    Ok(db.drop_db().await?)
}

/// Port, last number of the station, how, through what, and its first
/// address with its names.
async fn on(db: &TestDb, host: i64, at: i64) -> Result<Vec<String>> {
    let mut conn = db.store.pool().acquire().await?;
    let all = connected::stations(&mut conn, host, at, &|_| true).await?;
    Ok(all
        .iter()
        .map(|s| {
            let a = s.addresses.first();
            let words = [
                s.port.as_ref().map_or("?", |p| p.name.as_str()),
                s.mac.get(15..).unwrap_or(""),
                s.how.as_str(),
                s.via.as_deref().unwrap_or(""),
                s.host.as_ref().map_or("", |h| h.name.as_str()),
                a.map_or("", |a| a.address.as_str()),
                a.and_then(|a| a.dns.as_deref().or(a.netbios.as_deref()))
                    .unwrap_or(""),
            ];
            let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
            words.join(" ")
        })
        .collect())
}

#[tokio::test]
async fn what_is_connected_to_a_device() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    let sw = host(&db, "sw-01", "10.20.0.2").await?;
    let far = host(&db, "sw-far", "10.20.0.3").await?;
    let (c, s) = (with_ports(&db, core, 4).await?, with_ports(&db, sw, 4).await?);
    let mac = |n: u8| format!("02:00:00:00:00:{n:02x}");
    // 0/1 of the core leads to sw-01, 0/2 to a switch that cannot be read,
    // and an access point is on 0/3 of sw-01.
    hears(&db, core, &[(c[0], sw, Some(s[3])), (c[1], far, None)], T0).await?;
    let ap = Heard {
        interface_id: Some(s[2]),
        protocol: "lldp".to_owned(),
        key: "ap".to_owned(),
        name: "ap-lobby".to_owned(),
        kind: "access_point".to_owned(),
        address: Some("10.20.5.9".parse()?),
        ..Heard::default()
    };
    let up = Heard {
        interface_id: Some(s[3]),
        protocol: "lldp".to_owned(),
        key: "core".to_owned(),
        kind: "switch".to_owned(),
        peer_id: Some(core),
        ..Heard::default()
    };
    let mut tx = db.store.pool().begin().await?;
    neighbors::sync(&mut tx, sw, &[ap, up], true, T0).await?;
    let arp: Vec<HasAddress> = [(1, 1), (7, 7), (9, 9)]
        .iter()
        .map(|(n, a)| {
            Ok::<_, anyhow::Error>(HasAddress {
                interface_id: Some(c[3]),
                address: format!("10.20.5.{a}").parse()?,
                mac: mac(*n),
            })
        })
        .collect::<Result<_>>()?;
    stations::sync_arp(&mut tx, core, &arp, true, T0).await?;
    sentinel_store::connected::named(&mut tx, "10.20.5.1", Some("pc-0042.example.org"), None, None, T0)
        .await?;
    sentinel_store::connected::named(&mut tx, "10.20.5.7", None, Some("NAS"), None, T0).await?;
    sentinel_store::connected::named(&mut tx, "10.20.5.9", None, None, None, T0).await?;
    tx.commit().await?;
    has(&db, core, &[(c[0], mac(1)), (c[0], mac(2)), (c[1], mac(3))], T0).await?;
    has(
        &db,
        sw,
        &[(s[0], mac(1)), (s[2], mac(2)), (s[2], mac(9)), (s[3], mac(3))],
        T0,
    )
    .await?;
    links(&db, T0).await?;

    assert_eq!(
        on(&db, sw, T0 + 60).await?,
        [
            "0/1 01 port 10.20.5.1 pc-0042.example.org",
            "0/3 02 access_point ap-lobby",
            // The access point itself.
            "0/3 09 port 10.20.5.9",
        ]
    );
    // What is closer to sw-01 is not on the list of the core.
    assert_eq!(
        on(&db, core, T0 + 60).await?,
        ["0/2 03 switch sw-far", "0/4 07 arp 10.20.5.7 NAS"]
    );
    // Not seen for a day: not there.
    assert_eq!(on(&db, far, T0).await?, Vec::<String>::new());
    let mut conn = db.store.pool().acquire().await?;
    let none = connected::stations(&mut conn, core, T0 + 60, &|_| false).await?;
    assert_eq!(none[0].via, None, "the name of a host that may not be seen");
    // Names are asked for once a day.
    let ask = sentinel_store::connected::nameless(&mut conn, T0 + 60, 10).await?;
    assert_eq!(ask, Vec::<String>::new());
    let ask = sentinel_store::connected::nameless(&mut conn, T0 + 90_000, 10).await?;
    assert_eq!(ask, ["10.20.5.1", "10.20.5.7", "10.20.5.9"]);
    drop(conn);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn hosts_that_share_a_port_or_an_address() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let core = host(&db, "core-sw-01", "10.20.0.1").await?;
    // A server with a virtual one on it, which is in Sentinel twice.
    let metal = host(&db, "vm-host-01", "10.20.0.8").await?;
    let vm = host(&db, "app-01", "10.20.0.9").await?;
    let site = host(&db, "app-01 website", "10.20.0.9").await?;
    let c = with_ports(&db, core, 4).await?;
    let mac = |n: u8| format!("02:00:00:00:00:{n:02x}");
    let arp = async |all: &[(u8, u8)], at: i64| -> Result<()> {
        let all: Vec<HasAddress> = all
            .iter()
            .map(|(n, a)| {
                Ok::<_, anyhow::Error>(HasAddress {
                    interface_id: Some(c[3]),
                    address: format!("10.20.0.{a}").parse()?,
                    mac: mac(*n),
                })
            })
            .collect::<Result<_>>()?;
        let mut tx = db.store.pool().begin().await?;
        stations::sync_arp(&mut tx, core, &all, true, at).await?;
        Ok(tx.commit().await?)
    };
    let who = async |at: i64| -> Result<Vec<(String, Vec<i64>, bool)>> {
        let mut conn = db.store.pool().acquire().await?;
        let all = connected::stations(&mut conn, core, at, &|_| true).await?;
        Ok(all
            .into_iter()
            .map(|s| {
                let hosts = s.host.into_iter().chain(s.also).map(|h| h.id).collect();
                (s.mac, hosts, s.in_sentinel)
            })
            .collect())
    };
    let both = [(c[1], mac(8)), (c[1], mac(9))];
    arp(&[(8, 8), (9, 9)], T0).await?;
    has(&db, core, &both, T0).await?;
    let known = vec![(mac(8), vec![metal], true), (mac(9), vec![vm, site], true)];
    assert_eq!(who(T0 + 60).await?, known);
    // All of them are on that port.
    let on = |h: i64| format!("{core} 0/2 - {h} ? worked_out");
    assert_eq!(links(&db, T0 + 60).await?.0, [on(metal), on(vm), on(site)]);
    // On the map each has a line of its own to the switch.
    let mut conn = db.store.pool().acquire().await?;
    let view = View {
        access: true,
        aps: true,
        servers: true,
        fold: 6,
        group: sentinel_server::maps::Group::Site,
        routing: false,
    };
    let map = World::read(&mut conn, 1).await?.network(view);
    drop(conn);
    let lines: Vec<_> = map.links.iter().map(|l| (l.a, l.b)).collect();
    assert_eq!(lines, [(core, metal), (core, vm), (core, site)]);

    // The router forgot the address for now: it is still theirs,
    arp(&[(8, 8)], T0 + 3600).await?;
    has(&db, core, &both, T0 + 3600).await?;
    assert_eq!(who(T0 + 3660).await?, known);
    // until something else has it.
    arp(&[(8, 8), (7, 9)], T0 + 7200).await?;
    has(&db, core, &both, T0 + 7200).await?;
    let now = who(T0 + 7260).await?;
    assert!(now.contains(&(mac(9), vec![], false)), "{now:?}");
    assert!(now.contains(&(mac(7), vec![vm, site], true)), "{now:?}");
    Ok(db.drop_db().await?)
}
