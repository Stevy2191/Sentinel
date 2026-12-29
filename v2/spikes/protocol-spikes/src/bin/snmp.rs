//! Spike: async-snmp against the snmpsim simulator (of Sentinel 1, since removed).
//!
//! Run the simulator, then: `cargo run -p protocol-spikes --bin snmp [host]`
//! Checks v2c GET, GETBULK walk of ifTable, SNMPv3 authPriv (SHA + AES),
//! a wrong-community timeout, and 30 concurrent polls.

use std::time::{Duration, Instant};

use anyhow::Context;
use async_snmp::{Auth, AuthProtocol, Client, PrivProtocol, UsmConfig, oid};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let host = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1".to_owned());

    // 1. v2c GET sysName.0
    let c = Client::builder((host.as_str(), 1161), Auth::v2c("edgeswitch"))
        .request_timeout(Duration::from_secs(2))
        .connect()
        .await?;
    let r = c.get(&oid!(1, 3, 6, 1, 2, 1, 1, 5, 0)).await.context("v2c get")?;
    println!("v2c GET sysName: {:?}", r.varbinds.first().map(|v| &v.value));

    // 2. GETBULK walk of ifTable
    let t = Instant::now();
    let rows = c.bulk_walk(oid!(1, 3, 6, 1, 2, 1, 2, 2), 25)?.collect().await?;
    println!("bulk walk ifTable: {} varbinds in {:?}", rows.len(), t.elapsed());

    // 3. SNMPv3 authPriv
    let v3 = UsmConfig::new("sentinel-priv").auth_priv(
        AuthProtocol::Sha1,
        "authpass123",
        PrivProtocol::Aes128,
        "privpass123",
    )?;
    let c3 = Client::builder((host.as_str(), 1161), v3)
        .request_timeout(Duration::from_secs(3))
        .connect()
        .await?;
    let r = c3.get(&oid!(1, 3, 6, 1, 2, 1, 1, 5, 0)).await.context("v3 get")?;
    println!(
        "v3 authPriv GET sysName: {:?}",
        r.varbinds.first().map(|v| &v.value)
    );

    // 4. Wrong community: should time out cleanly, not hang or panic.
    let bad = Client::builder((host.as_str(), 1161), Auth::v2c("nope"))
        .request_timeout(Duration::from_millis(500))
        .connect()
        .await?;
    let t = Instant::now();
    let res = bad.get(&oid!(1, 3, 6, 1, 2, 1, 1, 5, 0)).await;
    println!(
        "wrong community: {} after {:?}",
        if res.is_err() {
            "error (expected)"
        } else {
            "answered?!"
        },
        t.elapsed()
    );

    // 5. 30 simulated devices polled at once, ifTable each.
    let t = Instant::now();
    let mut tasks = Vec::new();
    for port in 1161..=1190u16 {
        let host = host.clone();
        tasks.push(tokio::spawn(async move {
            let c = Client::builder((host.as_str(), port), Auth::v2c("cisco"))
                .request_timeout(Duration::from_secs(3))
                .connect()
                .await?;
            let n = c
                .bulk_walk(oid!(1, 3, 6, 1, 2, 1, 2, 2), 25)?
                .collect()
                .await?
                .len();
            anyhow::Ok(n)
        }));
    }
    let mut total = 0;
    let mut failed = 0;
    for task in tasks {
        match task.await? {
            Ok(n) => total += n,
            Err(e) => {
                failed += 1;
                eprintln!("  poll failed: {e}");
            }
        }
    }
    println!(
        "30 concurrent ifTable walks: {total} varbinds, {failed} failed, {:?}",
        t.elapsed()
    );
    Ok(())
}
