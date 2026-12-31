//! Reading simulated devices, the bad ones included.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use anyhow::Result;
use async_snmp::{AuthProtocol, ErrorStatus, PrivProtocol};
use sentinel_simdevice::{Access, Device as Sim, Serving, User, serve};
use sentinel_snmp::{Auth, Limits, Login, Oid, Privacy, Snmp, SnmpError, Value};

const SWITCH: &str = include_str!("../../sentinel-simdevice/devices/edgeswitch.snmprec");
const UPS: &str = include_str!("../../sentinel-simdevice/devices/ups.snmprec");
const CISCO: &str = include_str!("../../sentinel-simdevice/devices/cisco.snmprec");

fn oid(s: &str) -> Oid {
    Oid::parse(s).expect("an OID")
}

fn if_entry() -> Oid {
    oid("1.3.6.1.2.1.2.2.1")
}

fn limits() -> Limits {
    Limits {
        timeout: Duration::from_millis(300),
        retries: 0,
        ..Limits::default()
    }
}

fn any() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

async fn sim(text: &str) -> Result<Serving> {
    serve(any(), Sim::from_text(text)?, Access::community("public")).await
}

fn user() -> User {
    User {
        name: "sentinel".to_owned(),
        auth: (AuthProtocol::Sha256, "authpass123".to_owned()),
        privacy: Some((PrivProtocol::Aes128, "privpass123".to_owned())),
    }
}

async fn sim_v3() -> Result<Serving> {
    let access = Access {
        users: vec![user()],
        ..Access::community("public")
    };
    serve(any(), Sim::from_text(SWITCH)?, access).await
}

fn v3(user: &str, password: &str, privacy: Option<(Privacy, &str)>) -> Login {
    Login::v3(user, (Auth::Sha256, password), privacy).expect("a sign-in")
}

#[tokio::test]
async fn one_bad_value_does_not_cost_the_others() -> Result<()> {
    let ups = sim(UPS).await?;
    let (name, uptime) = (oid("1.3.6.1.2.1.1.5.0"), oid("1.3.6.1.2.1.1.3.0"));
    let nothing = oid("1.3.6.1.2.1.1.99.0");
    for login in [Login::v2c("public"), Login::v1("public")] {
        let snmp = Snmp::default();
        let mut d = snmp.device(ups.addr, &login, limits()).await?;
        // The UPS answers badValue to its uptime.
        let got = d.get(&[name.clone(), uptime.clone(), nothing.clone()]).await?;
        assert_eq!(got.len(), 1, "{login:?}: {got:?}");
        assert!(got[&name].text().is_some());
        let alone = d.get(std::slice::from_ref(&uptime)).await;
        assert!(
            matches!(alone, Err(SnmpError::Refused(_))),
            "{login:?}: {alone:?}"
        );
        assert!(alone.is_err_and(|e| e.answered()));
        // Not having something is no error.
        assert!(d.get(std::slice::from_ref(&nothing)).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn too_many_values_are_asked_for_one_at_a_time() -> Result<()> {
    let s = sim(SWITCH).await?;
    s.device.quirks(|q| q.max_values = Some(3));
    let snmp = Snmp::default();
    let mut d = snmp.device(s.addr, &Login::v2c("public"), limits()).await?;
    let names: Vec<Oid> = (1..=6).map(|n| oid(&format!("1.3.6.1.2.1.1.{n}.0"))).collect();
    assert_eq!(d.get(&names).await?.len(), 6);
    Ok(())
}

#[tokio::test]
async fn tables_are_the_same_in_every_version() -> Result<()> {
    let s = sim_v3().await?;
    let snmp = Snmp::default();
    let mut all = Vec::new();
    for login in [
        Login::v1("public"),
        Login::v2c("public"),
        v3("sentinel", "authpass123", Some((Privacy::Aes128, "privpass123"))),
    ] {
        let mut d = snmp.device(s.addr, &login, limits()).await?;
        // ifDescr and ifOperStatus.
        let t = d.table(&if_entry(), &[2, 8]).await?;
        assert!(t.complete);
        assert!(t.rows.len() > 10);
        assert!(
            t.rows
                .values()
                .all(|r| r[&2].text().is_some() && r[&8].int().is_some())
        );
        all.push(t);
    }
    assert!(all.windows(2).all(|w| w[0] == w[1]));
    Ok(())
}

#[tokio::test]
async fn a_device_that_refuses_bulk_is_read_one_by_one() -> Result<()> {
    let s = sim(SWITCH).await?;
    let snmp = Snmp::default();
    let below = if_entry().child(2);
    let mut d = snmp.device(s.addr, &Login::v2c("public"), limits()).await?;
    let whole = d.walk(&below).await?;
    // tooBig for any answer with more than one value.
    s.device.quirks(|q| q.max_values = Some(1));
    assert_eq!(d.walk(&below).await?, whole);
    Ok(())
}

#[tokio::test]
async fn a_device_that_goes_in_circles_ends() -> Result<()> {
    let s = sim(SWITCH).await?;
    s.device
        .quirks(|q| q.loops_at = Some(oid("1.3.6.1.2.1.2.2.1.2.5")));
    let snmp = Snmp::default();
    let mut d = snmp.device(s.addr, &Login::v2c("public"), limits()).await?;
    let walk = d.walk(&if_entry()).await?;
    assert!(!walk.complete, "what is missing must not look gone");
    assert!(!walk.values.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_poll_cannot_take_more_than_it_may() -> Result<()> {
    let s = sim(SWITCH).await?;
    let snmp = Snmp::default();
    let few = Limits {
        values: 30,
        ..limits()
    };
    let mut d = snmp.device(s.addr, &Login::v2c("public"), few).await?;
    let walk = d.walk(&if_entry()).await?;
    assert_eq!((walk.values.len(), walk.complete), (30, false));
    assert!(!d.walk(&if_entry()).await?.complete);
    drop(d);

    // Slow, but every answer is in time.
    s.device.quirks(|q| q.delay = Duration::from_millis(100));
    let short = Limits {
        deadline: Duration::from_millis(500),
        per_walk: 1,
        ..limits()
    };
    let started = Instant::now();
    let mut d = snmp.device(s.addr, &Login::v2c("public"), short).await?;
    assert_eq!(d.walk(&if_entry()).await, Err(SnmpError::OutOfTime));
    assert!(started.elapsed() < Duration::from_secs(1));
    Ok(())
}

#[tokio::test]
async fn a_device_is_read_by_one_poll_at_a_time() -> Result<()> {
    let s = sim(SWITCH).await?;
    let snmp = Snmp::default();
    let login = Login::v2c("public");
    let first = snmp.device(s.addr, &login, limits()).await?;
    let short = Limits {
        deadline: Duration::from_millis(100),
        ..limits()
    };
    let second = snmp.device(s.addr, &login, short).await;
    assert_eq!(second.err(), Some(SnmpError::OutOfTime));
    drop(first);
    assert!(snmp.device(s.addr, &login, short).await.is_ok());
    Ok(())
}

/// A firewall can keep a source port on the wrong way after an outage.
#[tokio::test]
async fn every_poll_comes_from_a_port_of_its_own() -> Result<()> {
    let there = tokio::net::UdpSocket::bind(any()).await?;
    let (snmp, login) = (Snmp::default(), Login::v2c("public"));
    let mut from = std::collections::BTreeSet::new();
    for _ in 0..3 {
        let mut d = snmp.device(there.local_addr()?, &login, limits()).await?;
        assert!(d.hello().await.is_err());
        let mut buffer = [0; 1500];
        from.insert(there.recv_from(&mut buffer).await?.1);
    }
    // The system picks at random, so it may hit on the same one twice.
    assert!(from.len() > 1, "{from:?}");
    Ok(())
}

#[tokio::test]
async fn lost_messages_are_asked_for_again() -> Result<()> {
    let s = sim(SWITCH).await?;
    s.device.quirks(|q| q.lose_every = Some(4));
    let again = Limits {
        retries: 2,
        ..limits()
    };
    let snmp = Snmp::default();
    let mut d = snmp.device(s.addr, &Login::v2c("public"), again).await?;
    assert!(d.walk(&if_entry()).await?.complete);
    Ok(())
}

#[tokio::test]
async fn a_vlan_has_its_own_values() -> Result<()> {
    let access = Access {
        users: vec![user()],
        ..Access::community("public")
    };
    let device = Sim::from_text(CISCO)?;
    let mark = "1.3.6.1.2.1.17.4.3.1.1.2.0.0.0.0.1";
    let tree = [(
        oid(mark),
        sentinel_simdevice::Cell::Fixed(async_snmp::Value::Integer(7)),
    )];
    device.context("vlan-10", tree.into_iter().collect());
    let sw = serve(any(), device, access).await?;
    let snmp = Snmp::default();
    for login in [
        Login::v2c("public"),
        v3("sentinel", "authpass123", Some((Privacy::Aes128, "privpass123"))),
    ] {
        let mut d = snmp.device(sw.addr, &login, limits()).await?;
        d.in_vlan(Some(10)).await?;
        assert_eq!(
            d.get(&[oid(mark)]).await?.get(&oid(mark)),
            Some(&Value::Int(7)),
            "{login:?}"
        );
        d.in_vlan(None).await?;
        assert!(d.get(&[oid(mark)]).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn hello_says_who_is_there_and_what_is_wrong() -> Result<()> {
    let s = sim_v3().await?;
    let snmp = Snmp::default();
    let privacy = Some((Privacy::Aes128, "privpass123"));
    let hello = snmp
        .hello(s.addr, &v3("sentinel", "authpass123", privacy), limits())
        .await?;
    assert!(hello.name.is_some() && hello.description.is_some() && hello.object_id.is_some());

    for (login, why) in [
        (v3("nobody", "authpass123", privacy), SnmpError::UnknownUser),
        (v3("sentinel", "wrongpass123", privacy), SnmpError::WrongPassword),
        (
            v3("sentinel", "authpass123", Some((Privacy::Aes128, "wrongpass123"))),
            SnmpError::WrongPrivacy,
        ),
        (Login::v2c("nope"), SnmpError::NoAnswer { v3: false }),
    ] {
        let got = snmp.hello(s.addr, &login, limits()).await;
        assert_eq!(got.err(), Some(why), "{login:?}");
    }
    // Nobody there: that is not a wrong password.
    s.device.quirks(|q| q.silent = true);
    let login = v3("sentinel", "authpass123", privacy);
    let got = Snmp::default().hello(s.addr, &login, limits()).await;
    assert_eq!(got.err(), Some(SnmpError::NoAnswer { v3: true }));
    Ok(())
}

#[tokio::test]
async fn a_device_that_refuses_everything_is_there() -> Result<()> {
    let s = sim(SWITCH).await?;
    let system = oid("1.3.6.1.2.1.1");
    s.device
        .quirks(|q| q.refuse = vec![(system, ErrorStatus::GenErr)]);
    let got = Snmp::default()
        .hello(s.addr, &Login::v2c("public"), limits())
        .await;
    assert!(got.as_ref().is_err_and(SnmpError::answered), "{got:?}");
    Ok(())
}

/// An empty view, or one that does not exist, is no answer worth the name. A
/// device that has anything at all is fine, whatever it hides.
#[tokio::test]
async fn a_device_that_gives_nothing_says_so() -> Result<()> {
    let access = Access {
        users: vec![user()],
        ..Access::community("public")
    };
    let s = serve(any(), Sim::from_text(SWITCH)?, access).await?;
    let snmp = Snmp::default();
    let logins = [
        Login::v1("public"),
        Login::v2c("public"),
        v3("sentinel", "authpass123", Some((Privacy::Aes128, "privpass123"))),
    ];
    s.device.change(|tree| tree.clear());
    for login in &logins {
        let got = snmp.hello(s.addr, login, limits()).await;
        assert_eq!(got.err(), Some(SnmpError::NoData), "{login:?}");
    }
    // A single value anywhere: an uptime, a port, a maker's own, LLDP.
    for one in [
        "1.3.6.1.2.1.1.3.0",
        "1.3.6.1.2.1.2.2.1.2.1",
        "1.3.6.1.4.1.99999.1.0",
        "1.0.8802.1.1.2.1.3.2.0",
    ] {
        s.device.change(|tree| {
            tree.clear();
            tree.insert(
                oid(one),
                sentinel_simdevice::Cell::Fixed(async_snmp::Value::TimeTicks(7)),
            );
        });
        for login in &logins {
            let got = snmp.hello(s.addr, login, limits()).await;
            assert!(got.is_ok(), "{one} {login:?}: {got:?}");
        }
    }
    // One that errors is not one that has nothing.
    s.device.change(|tree| tree.clear());
    let system = oid("1.3.6.1.2.1.1");
    s.device
        .quirks(|q| q.refuse = vec![(system, ErrorStatus::GenErr)]);
    let got = snmp.hello(s.addr, &logins[1], limits()).await;
    assert!(matches!(got, Err(SnmpError::Refused(_))), "{got:?}");
    Ok(())
}

/// The same from a device that does not even say that there is no more: it
/// hands back every question as it came.
#[tokio::test]
async fn a_device_that_only_repeats_the_question_gives_nothing() -> Result<()> {
    let socket = tokio::net::UdpSocket::bind(any()).await?;
    let addr = socket.local_addr()?;
    let echo = tokio::spawn(async move {
        let mut buffer = vec![0; 65_536];
        while let Ok((n, from)) = socket.recv_from(&mut buffer).await {
            // Version and community (6 letters) come before the kind of
            // message: 2 + 3 + 8 bytes.
            buffer[13] = 0xa2;
            socket.send_to(&buffer[..n], from).await.ok();
        }
    });
    let got = Snmp::default().hello(addr, &Login::v1("public"), limits()).await;
    assert_eq!(got.err(), Some(SnmpError::NoData));
    echo.abort();
    Ok(())
}

#[test]
fn a_sign_in_is_never_written_out() {
    let all = [
        Login::v2c("community-x"),
        v3("user-x", "password-x", Some((Privacy::Aes256, "privacy-x"))),
    ];
    for login in all {
        assert!(!format!("{login:?}").contains("-x"));
    }
}

#[tokio::test]
async fn a_long_table_is_read_in_pieces() -> Result<()> {
    let s = sim(SWITCH).await?;
    let snmp = Snmp::default();
    let name = if_entry().child(2);
    for login in [Login::v2c("public"), Login::v1("public")] {
        let whole = snmp.device(s.addr, &login, limits()).await?.walk(&name).await?;
        assert!(whole.complete && whole.values.len() > 25);
        let (mut got, mut after, mut pieces) = (Vec::new(), None, 0);
        loop {
            // No time at all: one answer each.
            let mut d = snmp.device(s.addr, &login, limits()).await?;
            let (part, next) = d.walk_on(&name, after.as_ref(), Instant::now()).await?;
            got.extend(part.values);
            pieces += 1;
            after = next;
            if after.is_none() {
                assert!(part.complete);
                break;
            }
        }
        assert_eq!(got, whole.values, "{login:?}");
        assert!(pieces > 1);
    }
    // In circles: what came so far, and that it is not all.
    let at = name.child(5);
    s.device.quirks(|q| q.loops_at = Some(at));
    let mut d = snmp.device(s.addr, &Login::v1("public"), limits()).await?;
    let far = Instant::now() + Duration::from_secs(5);
    let (part, next) = d.walk_on(&name, None, far).await?;
    assert!(!part.complete && next.is_none() && part.values.len() == 5);
    Ok(())
}

/// Whatever comes back, a poll ends in time and without a panic.
#[tokio::test]
async fn garbled_answers_end_a_poll_in_time() -> Result<()> {
    use sentinel_simdevice::nonsense::{Dice, garble};
    let socket = tokio::net::UdpSocket::bind(any()).await?;
    let addr = socket.local_addr()?;
    let device = Sim::from_text(SWITCH)?;
    let garbler = tokio::spawn(async move {
        let mut dice = Dice::new(7);
        let mut buffer = vec![0; 65_536];
        while let Ok((n, from)) = socket.recv_from(&mut buffer).await {
            let asked = buffer[..n].to_vec().into();
            let good = sentinel_simdevice::serve::answer(&device, &Access::community("public"), asked);
            let mut answer = good.map(|a| a.to_vec()).unwrap_or_default();
            if !dice.one_in(3) {
                garble(&mut answer, &mut dice);
            }
            for _ in 0..=dice.below(2) {
                socket.send_to(&answer, from).await.ok();
            }
        }
    });
    let snmp = Snmp::default();
    let limits = Limits {
        timeout: Duration::from_millis(20),
        deadline: Duration::from_millis(400),
        ..limits()
    };
    let start = Instant::now();
    let (mut fine, polls) = (0, 60);
    for _ in 0..polls {
        let mut d = snmp.device(addr, &Login::v2c("public"), limits).await?;
        fine += u32::from(d.hello().await.is_ok());
        d.walk(&if_entry()).await.ok();
        d.get(&[oid("1.3.6.1.2.1.1.1.0"), oid("1.3.6.1.2.1.1.5.0")])
            .await
            .ok();
        d.table(&if_entry(), &[2, 8]).await.ok();
    }
    assert!(start.elapsed() < Duration::from_secs(45), "{:?}", start.elapsed());
    // Good answers still get through between the bad ones.
    assert!(fine > 0 && fine < polls, "{fine}");
    garbler.abort();
    Ok(())
}
