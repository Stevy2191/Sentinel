//! Spike (phase 3, A1): async-snmp against devices that behave badly, and at
//! the size Sentinel is for.
//!
//! `cargo run --release -p protocol-spikes --bin snmp_devices [snmpd]`, where
//! `snmpd` is the address of a Net-SNMP agent set up as in the README. Without
//! it only the simulated devices are asked.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_snmp::{
    Auth, AuthProtocol, Client, EngineCache, Error, Oid, PrivProtocol, Retry, UdpEndpoint, UsmConfig, oid,
};
use sentinel_simdevice::{Access, Device, User, serve};

const SWITCH: &str = include_str!("../../../../crates/sentinel-simdevice/devices/edgeswitch.snmprec");
const UPS: &str = include_str!("../../../../crates/sentinel-simdevice/devices/ups.snmprec");

fn name() -> Oid {
    oid!(1, 3, 6, 1, 2, 1, 1, 5, 0)
}

fn said(r: async_snmp::Result<async_snmp::FixedCardinalityResponse>) -> String {
    match r {
        Ok(r) => format!(
            "{:?}",
            r.varbinds.iter().map(|v| v.value.kind()).collect::<Vec<_>>()
        ),
        Err(e) => format!("{:?}: {}", e.exchange_source().kind(), e),
    }
}

async fn ask(addr: SocketAddr, auth: impl Into<Auth>, retries: u32) -> (String, Duration) {
    let t = Instant::now();
    let out = async {
        Client::builder(addr, auth)
            .request_timeout(Duration::from_secs(1))
            .retry(Retry::fixed(retries, Duration::ZERO).map_err(|e| Error::Config(e.to_string().into()))?)
            .connect()
            .await?
            .get(&name())
            .await
    }
    .await;
    (said(out), t.elapsed())
}

fn v3(user: &str, auth: AuthProtocol, privacy: PrivProtocol, secret: &str) -> anyhow::Result<UsmConfig> {
    Ok(UsmConfig::new(user.to_owned()).auth_priv(auth, "authpass123", privacy, secret)?)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let any: SocketAddr = "127.0.0.1:0".parse()?;

    println!("## A device that refuses a whole GET over one value");
    let ups = serve(any, Device::from_text(UPS)?, Access::community("public")).await?;
    let c = Client::builder(ups.addr, Auth::v2c("public")).connect().await?;
    let up = oid!(1, 3, 6, 1, 2, 1, 1, 3, 0);
    println!("both: {}", said(c.get_many(&[name(), up.clone()]).await));
    println!("one : {}", said(c.get(&name()).await));

    println!("\n## Dead device, wrong community: how long until we know");
    let dead: SocketAddr = "127.0.0.1:9".parse()?;
    let silent = serve(any, Device::from_text(UPS)?, Access::community("public")).await?;
    silent.device.quirks(|q| q.silent = true);
    for (what, addr, community) in [
        ("closed port", dead, "public"),
        ("silent", silent.addr, "public"),
        ("wrong community", ups.addr, "nope"),
    ] {
        for retries in [0, 1] {
            let (r, t) = ask(addr, Auth::v2c(community), retries).await;
            println!("{what}, 1 s, {retries} retries: {t:.1?} {r}");
        }
    }

    println!("\n## SNMPv3: what a mistake looks like");
    let user = User {
        name: "sentinel".to_owned(),
        auth: (AuthProtocol::Sha256, "authpass123".to_owned()),
        privacy: Some((PrivProtocol::Aes128, "privpass123".to_owned())),
    };
    let mut targets = vec![];
    let access = Access {
        users: vec![user],
        ..Access::default()
    };
    let sim = serve(any, Device::from_text(SWITCH)?, access.clone()).await?;
    targets.push(("simulated", sim.addr, "sentinel"));
    let agent = std::env::args().nth(1).map(|a| a.parse()).transpose()?;
    if let Some(a) = agent {
        targets.push(("Net-SNMP", a, "aes128"));
    }
    for (what, addr, user) in &targets {
        let good = v3(user, AuthProtocol::Sha256, PrivProtocol::Aes128, "privpass123")?;
        println!("{what}, right: {:?}", ask(*addr, good, 0).await);
        let nobody = v3(
            "nobody",
            AuthProtocol::Sha256,
            PrivProtocol::Aes128,
            "privpass123",
        )?;
        println!("{what}, unknown user: {:?}", ask(*addr, nobody, 0).await);
        let auth = UsmConfig::new((*user).to_owned()).auth_priv(
            AuthProtocol::Sha256,
            "wrongpass123",
            PrivProtocol::Aes128,
            "privpass123",
        )?;
        println!("{what}, wrong auth password: {:?}", ask(*addr, auth, 0).await);
        let privacy = v3(user, AuthProtocol::Sha256, PrivProtocol::Aes128, "wrongpass123")?;
        println!(
            "{what}, wrong privacy password: {:?}",
            ask(*addr, privacy, 0).await
        );
        let weak = UsmConfig::new((*user).to_owned()).auth(AuthProtocol::Sha256, "authpass123")?;
        println!("{what}, no privacy: {:?}", ask(*addr, weak, 0).await);
    }
    if let Some(a) = agent {
        for (user, p) in [
            ("aes256", PrivProtocol::Aes256Blumenthal),
            ("aes256c", PrivProtocol::Aes256Reeder),
        ] {
            println!(
                "Net-SNMP, {user}: {:?}",
                ask(a, v3(user, AuthProtocol::Sha512, p, "privpass123")?, 0).await
            );
        }
    }

    println!("\n## A device that restarts while its engine is cached");
    let cache = Arc::new(EngineCache::new());
    let login = || {
        v3(
            "sentinel",
            AuthProtocol::Sha256,
            PrivProtocol::Aes128,
            "privpass123",
        )
    };
    let c = Client::builder(sim.addr, login()?)
        .engine_cache(cache.clone())
        .request_timeout(Duration::from_secs(1))
        .retry(Retry::none())
        .connect()
        .await?;
    println!("before: {}", said(c.get(&name()).await));
    let addr = sim.addr;
    drop(sim);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let again = Access {
        engine_boots: 2,
        ..access
    };
    let _sim = serve(addr, Device::from_text(SWITCH)?, again).await?;
    println!("after, first: {}", said(c.get(&name()).await));
    println!("after, second: {}", said(c.get(&name()).await));

    println!("\n## 500 switches of 52 ports, one socket, ifTable and ifXTable each");
    let mut fleet = Vec::new();
    for n in 0..500u32 {
        let addr = SocketAddr::from(([127, 1, u8::try_from(n / 250)?, u8::try_from(n % 250 + 1)?], 1161));
        fleet.push(serve(addr, Device::from_text(SWITCH)?, Access::community("public")).await?);
    }
    let socket = UdpEndpoint::builder()
        .bind("0.0.0.0:0")
        .recv_buffer_size(4 << 20)
        .spawn()
        .await?;
    for at_once in [64, 500] {
        let slots = Arc::new(tokio::sync::Semaphore::new(at_once));
        let t = Instant::now();
        let mut tasks = Vec::new();
        for s in &fleet {
            let c = Client::builder(s.addr, Auth::v2c("public"))
                .request_timeout(Duration::from_secs(2))
                .retry(Retry::fixed(1, Duration::ZERO)?)
                .build_with(&socket)
                .await?;
            let slots = slots.clone();
            tasks.push(tokio::spawn(async move {
                let _slot = slots.acquire_owned().await?;
                let mut n = 0;
                for table in [oid!(1, 3, 6, 1, 2, 1, 2, 2), oid!(1, 3, 6, 1, 2, 1, 31, 1, 1)] {
                    n += c.bulk_walk(table, 25)?.collect().await?.len();
                }
                anyhow::Ok(n)
            }));
        }
        let (mut values, mut failed) = (0, 0);
        for task in tasks {
            match task.await? {
                Ok(n) => values += n,
                Err(e) => {
                    failed += 1;
                    if failed == 1 {
                        println!("first failure: {e}");
                    }
                }
            }
        }
        println!(
            "{at_once} at once: {values} values, {failed} failed, {:.1?}",
            t.elapsed()
        );
    }
    println!("{:?}", socket.stats());
    Ok(())
}
