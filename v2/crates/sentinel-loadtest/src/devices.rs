//! Simulated switches by the hundred (task B7 of phase 3).

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use reqwest::Method;
use sentinel_simdevice::{Access, Device, made, serve as serve_device};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::{Api, Opts};

/// The folder that `seed-devices` makes, and the credential it looks for.
const NAME: &str = "lt-devices";
/// The community of the simulated switches.
const COMMUNITY: &str = "lt-public";

fn address(first: Ipv4Addr, n: u32) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(first) + n)
}

/// Serves the switches until Ctrl+C. All of `127.0.0.0/8` is this machine,
/// so each gets an address of its own.
pub async fn serve(o: &Opts) -> Result<()> {
    let count = u32::try_from(o.num("devices", 500)?)?;
    let ports = u32::try_from(o.num("ports", 50)?)?;
    let first: Ipv4Addr = o.str("bind", "127.1.0.1").parse().context("--bind")?;
    let port = u16::try_from(o.num("port", 21_610)?)?;
    let dead = u32::try_from(o.num("dead", 0)?)?;
    let delay = Duration::from_millis(o.num("delay-ms", 2)?);
    let mut all = Vec::new();
    for n in 0..count {
        let device = Device::new(made::switch(n, ports));
        device.quirks(|q| {
            // The last ones are off.
            q.silent = n >= count.saturating_sub(dead);
            q.delay = delay;
        });
        let addr = SocketAddr::from((address(first, n), port));
        all.push(serve_device(addr, device, Access::community(COMMUNITY)).await?);
    }
    println!(
        "devices: {count} switches with {ports} ports on {first} to {}, port {port}; {dead} say nothing",
        address(first, count.saturating_sub(1))
    );
    let mut last = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.tick().await;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            _ = tick.tick() => {
                let now: u64 = all.iter().map(|s| s.device.requests()).sum();
                println!("devices: {} requests in the last minute", now - last);
                last = now;
            }
        }
    }
}

/// Adds the switches: a folder that says how they are asked, a host for each, and four checks.
pub async fn seed(o: &Opts) -> Result<()> {
    let api = Api::new(&o.need("url")?, &o.need("token")?)?;
    let count = u32::try_from(o.num("devices", 500)?)?;
    let first: Ipv4Addr = o.str("address", "127.1.0.1").parse().context("--address")?;
    let port = o.num("port", 21_610)?;
    let started = Instant::now();
    // A token may not add credentials, so a person does it.
    let all = api.ok(Method::GET, "/api/v2/credentials", None).await?;
    let credential = named(&all).next().ok_or_else(|| {
        anyhow!("add a credential first, on Configure > Credentials: name {NAME}, SNMP v2c, community {COMMUNITY}, used everywhere")
    })?;
    let folder = made(&api, "/api/v2/folders", &json!({"name": NAME, "parent_id": 1})).await?;
    for (key, value) in [
        ("snmp.credentials", json!([credential])),
        ("snmp.port", json!(port)),
    ] {
        api.ok(
            Method::PUT,
            &format!("/api/v2/folders/{folder}/settings/{key}"),
            Some(&json!({ "value": value })),
        )
        .await?;
    }
    let limit = Arc::new(Semaphore::new(16));
    let mut tasks = Vec::new();
    for n in 0..count {
        let (api, limit) = (api.clone(), limit.clone());
        tasks.push(tokio::spawn(async move {
            let _permit = limit.acquire_owned().await?;
            let host = made(
                &api,
                "/api/v2/hosts",
                &json!({"folder_id": folder, "name": format!("lt-sw-{n:04}"), "address": address(first, n)}),
            )
            .await?;
            // "SNMP answers" comes with the first of them.
            for (name, params) in [
                ("Restarted", json!({"part": "restart"})),
                (
                    "CPU",
                    json!({"part": "health", "metric": "cpu_pct", "instance": ""}),
                ),
                (
                    "Temp 1",
                    json!({"part": "health", "metric": "temperature", "instance": "Temp 1"}),
                ),
            ] {
                made(
                    &api,
                    &format!("/api/v2/hosts/{host}/services"),
                    &json!({"name": name, "kind": "snmp", "params": params}),
                )
                .await?;
            }
            Ok::<_, anyhow::Error>(())
        }));
    }
    for t in tasks {
        t.await??;
    }
    println!(
        "seed-devices: {count} switches in {:.0} s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

async fn made(api: &Api, path: &str, body: &Value) -> Result<i64> {
    let v = api.ok(Method::POST, path, Some(body)).await?;
    v["id"].as_i64().ok_or_else(|| anyhow!("no id: {v}"))
}

/// Ids of what is called [`NAME`] in a list.
fn named(all: &Value) -> impl Iterator<Item = i64> {
    let rows = all.as_array().into_iter().flatten();
    rows.filter(|v| v["name"] == NAME)
        .filter_map(|v| v["id"].as_i64())
}

/// Removes the folder, after the hosts.
pub async fn cleanup(api: &Api) -> Result<()> {
    let all = api.ok(Method::GET, "/api/v2/folders", None).await?;
    for id in named(&all) {
        api.ok(Method::DELETE, &format!("/api/v2/folders/{id}"), None)
            .await?;
        println!("cleanup: removed the folder {NAME}; its credential of the same name is yours to delete");
    }
    Ok(())
}
