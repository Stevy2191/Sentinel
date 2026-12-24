//! The simulated devices, asked by a real client.

use std::time::Duration;

use async_snmp::{
    Auth, AuthProtocol, Client, CommandContext, Error, ErrorStatus, PrivProtocol, Retry, UsmConfig, Value,
    oid,
};
use sentinel_simdevice::{Access, Cell, Device, User, serve};

const EDGESWITCH: &str = include_str!("../devices/edgeswitch.snmprec");
const UPS: &str = include_str!("../devices/ups.snmprec");

fn device(text: &str) -> Device {
    Device::from_text(text).expect("reads")
}

async fn client(
    addr: std::net::SocketAddr,
    auth: impl Into<Auth>,
) -> async_snmp::Client<async_snmp::UdpHandle> {
    Client::builder(addr, auth)
        .request_timeout(Duration::from_millis(500))
        .retry(Retry::none())
        .connect()
        .await
        .expect("connects")
}

fn status(e: &Error) -> Option<ErrorStatus> {
    match e.exchange_source() {
        Error::Snmp { status, .. } => Some(*status),
        _ => None,
    }
}

#[tokio::test]
async fn a_switch_is_read_and_walked() {
    let s = serve(
        "127.0.0.1:0".parse().expect("address"),
        device(EDGESWITCH),
        Access::community("public"),
    )
    .await
    .expect("serves");
    let c = client(s.addr, Auth::v2c("public")).await;
    let r = c.get(&oid!(1, 3, 6, 1, 2, 1, 1, 5, 0)).await.expect("answers");
    assert_eq!(r.varbinds[0].value.as_str(), Some("sim-edgeswitch"));
    // 52 ports with 14 columns.
    let rows = c
        .bulk_walk(oid!(1, 3, 6, 1, 2, 1, 2, 2), 25)
        .expect("walk")
        .collect()
        .await
        .expect("walks");
    assert_eq!(rows.len(), 52 * 14);
    // Counters move, and start over after a restart.
    let octets = oid!(1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 6, 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let before = c.get(&octets).await.expect("answers").varbinds[0].value.as_u64();
    assert!(before > Some(500), "{before:?}");
    s.device.restart();
    let after = c.get(&octets).await.expect("answers").varbinds[0].value.as_u64();
    assert!(after < before, "{after:?} {before:?}");
    // A wrong community gets no answer.
    let wrong = client(s.addr, Auth::v2c("nope")).await;
    let e = wrong.get(&octets).await.expect_err("silence");
    assert!(matches!(e.exchange_source(), Error::Timeout(_)), "{e}");
}

#[tokio::test]
async fn a_ups_card_refuses_a_request_over_one_value() {
    let s = serve(
        "127.0.0.1:0".parse().expect("address"),
        device(UPS),
        Access::community("public"),
    )
    .await
    .expect("serves");
    let c = client(s.addr, Auth::v2c("public")).await;
    let name = oid!(1, 3, 6, 1, 2, 1, 1, 5, 0);
    let e = c
        .get_many(&[name.clone(), oid!(1, 3, 6, 1, 2, 1, 1, 3, 0)])
        .await
        .expect_err("refused");
    assert_eq!(status(&e), Some(ErrorStatus::BadValue));
    assert!(c.get(&name).await.is_ok());
}

#[tokio::test]
async fn v1_has_no_64_bit_counters() {
    let s = serve(
        "127.0.0.1:0".parse().expect("address"),
        device(EDGESWITCH),
        Access::community("public"),
    )
    .await
    .expect("serves");
    let c = client(s.addr, Auth::v1("public")).await;
    let e = c
        .get(&oid!(1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 6, 1))
        .await
        .expect_err("refused");
    assert_eq!(status(&e), Some(ErrorStatus::NoSuchName));
    let rows = c
        .walk(oid!(1, 3, 6, 1, 2, 1, 31, 1, 1, 1))
        .expect("walk")
        .collect()
        .await
        .expect("walks");
    assert_eq!(rows.len(), 52 * 4);
}

#[tokio::test]
async fn v3_users_contexts_and_quirks() {
    let d = device(EDGESWITCH);
    let mut vlan = sentinel_simdevice::Tree::new();
    vlan.insert(
        oid!(1, 3, 6, 1, 2, 1, 17, 1, 2, 0),
        Cell::Fixed(Value::Integer(24)),
    );
    d.context("vlan-10", vlan);
    let user = User {
        name: "sentinel".to_owned(),
        auth: (AuthProtocol::Sha256, "authpass123".to_owned()),
        privacy: Some((PrivProtocol::Aes128, "privpass123".to_owned())),
    };
    let access = Access {
        users: vec![user],
        ..Access::community("public")
    };
    let s = serve("127.0.0.1:0".parse().expect("address"), d, access)
        .await
        .expect("serves");
    let login = |privacy: &str| {
        UsmConfig::new("sentinel")
            .auth_priv(AuthProtocol::Sha256, "authpass123", PrivProtocol::Aes128, privacy)
            .expect("keys")
    };
    let c = client(s.addr, login("privpass123")).await;
    let name = oid!(1, 3, 6, 1, 2, 1, 1, 5, 0);
    let r = c.get(&name).await.expect("answers");
    assert_eq!(r.varbinds[0].value.as_str(), Some("sim-edgeswitch"));
    let bridge = oid!(1, 3, 6, 1, 2, 1, 17, 1, 2, 0);
    let in_vlan = Client::builder(s.addr, login("privpass123"))
        .command_context(CommandContext::authoritative("vlan-10"))
        .connect()
        .await
        .expect("connects");
    let r = in_vlan.get(&bridge).await.expect("answers");
    assert_eq!(r.varbinds[0].value.as_i32(), Some(24));
    let by_community = client(s.addr, Auth::v2c("public@10")).await;
    let r = by_community.get(&bridge).await.expect("answers");
    assert_eq!(r.varbinds[0].value.as_i32(), Some(24));

    // Off: nothing at all, and the time it takes is the one we set.
    s.device.quirks(|q| q.silent = true);
    let t = std::time::Instant::now();
    let c = client(s.addr, Auth::v2c("public")).await;
    assert!(c.get(&name).await.is_err());
    assert!(t.elapsed() < Duration::from_millis(900), "{:?}", t.elapsed());
}
