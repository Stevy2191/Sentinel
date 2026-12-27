//! Simulated switches by the hundred (task B7 of phase 3).

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use reqwest::Method;
use sentinel_simdevice::campus::{Campus, Size};
use sentinel_simdevice::{
    Access, Cell, Device, Serving, ServingSsh, host_key, made, serve as serve_device, serve_ssh_at,
};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::{Api, Opts};

/// The folder that `seed-devices` makes, and the credential it looks for.
const NAME: &str = "lt-devices";
/// The credential for their command line.
const SSH_NAME: &str = "lt-ssh";
/// A line in the configuration of one in ten switches changes this often.
const EDITED: Duration = Duration::from_secs(1800);
/// The community of the simulated switches.
const COMMUNITY: &str = "lt-public";

fn address(first: Ipv4Addr, n: u32) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(first) + n)
}

fn size(o: &Opts) -> Result<Size> {
    Ok(Size {
        switches: u32::try_from(o.num("devices", 500)?)?,
        ports: u32::try_from(o.num("ports", 50)?)?,
        sites: u32::try_from(o.num("sites", 10)?)?,
        stations: u32::try_from(o.num("stations", 0)?)?,
        first: o.str("bind", "127.1.0.1").parse().context("--bind")?,
        stations_at: o
            .str("stations-at", "10.20.0.1")
            .parse()
            .context("--stations-at")?,
    })
}

/// Serves the switches until Ctrl+C. All of `127.0.0.0/8` is this machine,
/// so each gets an address of its own. With `--stations` they are a network:
/// cables between them, and end devices that are carried around.
pub async fn serve(o: &Opts) -> Result<()> {
    let count = u32::try_from(o.num("devices", 500)?)?;
    let ports = u32::try_from(o.num("ports", 50)?)?;
    let first: Ipv4Addr = o.str("bind", "127.1.0.1").parse().context("--bind")?;
    let port = u16::try_from(o.num("port", 21_610)?)?;
    let dead = u32::try_from(o.num("dead", 0)?)?;
    let delay = Duration::from_millis(o.num("delay-ms", 2)?);
    let ssh = u16::try_from(o.num("ssh-port", 0)?)?;
    let moves = o.num("moves", 20)?;
    let size = size(o)?;
    let mut campus = (size.stations > 0).then(|| Campus::new(size)).transpose()?;
    let mut all: Vec<Serving> = Vec::new();
    let mut lines: Vec<ServingSsh> = Vec::new();
    for n in 0..count {
        let device = Device::new(match &campus {
            Some(c) => c.switch(n),
            None => made::switch(n, ports),
        });
        device.quirks(|q| {
            // The last ones are off.
            q.silent = n >= count.saturating_sub(dead);
            q.delay = delay;
        });
        let addr = SocketAddr::from((address(first, n), port));
        all.push(serve_device(addr, device, Access::community(COMMUNITY)).await?);
        // Those that are off have no command line either.
        if let Some(c) = campus
            .as_ref()
            .filter(|_| ssh > 0 && n < count.saturating_sub(dead))
        {
            let at = SocketAddr::from((address(first, n), ssh));
            lines.push(serve_ssh_at(c.cli(n, 0), host_key(false)?, at).await?);
        }
    }
    println!(
        "devices: {count} switches with {ports} ports on {first} to {}, port {port}; {dead} say nothing",
        address(first, count.saturating_sub(1))
    );
    if campus.is_some() {
        println!(
            "devices: {} sites, {} end devices, of which {moves} move each minute; {} answer over SSH",
            size.sites,
            size.stations,
            lines.len()
        );
    }
    let mut last = 0;
    let mut turn = 0_u64;
    let mut edits = tokio::time::interval(EDITED);
    edits.tick().await;
    let mut round = 0;
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.tick().await;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            _ = tick.tick() => {
                let now: u64 = all.iter().map(|s| s.device.requests()).sum();
                let signed_in: usize = lines.iter().map(|l| l.seen().passwords).sum();
                println!("devices: {} requests in the last minute, {signed_in} sign-ins so far", now - last);
                last = now;
                let Some(campus) = &mut campus else { continue };
                for _ in 0..moves {
                    // A large prime, so that they come from everywhere.
                    let s = u32::try_from(turn * 7919 % u64::from(size.stations))?;
                    turn += 1;
                    for (n, oid, port) in campus.carry(s) {
                        if let Some(d) = all.get(n as usize) {
                            d.device.change(|t| {
                                t.insert(oid, Cell::Fixed(port));
                            });
                        }
                    }
                }
            }
            _ = edits.tick() => {
                round += 1;
                let Some(campus) = &campus else { continue };
                for (l, n) in lines.iter().zip(0..) {
                    let cli = campus.cli(n, round);
                    *l.device.lock().map_err(|_| anyhow!("a switch fell over"))? = cli;
                }
            }
        }
    }
}

/// The settings of the folder: how the switches in it are asked.
fn settings(o: &Opts, all: &Value) -> Result<Vec<(&'static str, Value)>> {
    // A token may not add credentials, so a person does it.
    let find = |name: &str, what: &str| {
        named(all, name).next().ok_or_else(|| {
            anyhow!(
                "add a credential first, on Configure > Credentials: name {name}, {what}, used everywhere"
            )
        })
    };
    let snmp = find(NAME, &format!("SNMP v2c, community {COMMUNITY}"))?;
    let mut out = vec![
        ("snmp.credentials", json!([snmp])),
        ("snmp.port", json!(o.num("port", 21_610)?)),
    ];
    let ssh = o.num("ssh-port", 0)?;
    if ssh > 0 {
        let id = find(SSH_NAME, "SSH, user sentinel, password example-password")?;
        out.extend([
            ("ssh.credentials", json!([id])),
            ("ssh.port", json!(ssh)),
            ("config.system", json!("cisco_ios")),
        ]);
    }
    Ok(out)
}

/// Adds the switches: a folder that says how they are asked, a site in it for
/// each part of the network, a host for each switch, and four checks.
pub async fn seed(o: &Opts) -> Result<()> {
    let api = Api::new(&o.need("url")?, &o.need("token")?)?;
    let count = u32::try_from(o.num("devices", 500)?)?;
    let first: Ipv4Addr = o.str("address", "127.1.0.1").parse().context("--address")?;
    let started = Instant::now();
    let all = api.ok(Method::GET, "/api/v2/credentials", None).await?;
    let settings = settings(o, &all)?;
    let folder = made(&api, "/api/v2/folders", &json!({"name": NAME, "parent_id": 1})).await?;
    for (key, value) in settings {
        api.ok(
            Method::PUT,
            &format!("/api/v2/folders/{folder}/settings/{key}"),
            Some(&json!({ "value": value })),
        )
        .await?;
    }
    let size = size(o)?;
    let campus = (size.stations > 0).then(|| Campus::new(size)).transpose()?;
    let mut sites = Vec::new();
    if campus.is_some() {
        for n in 0..size.sites {
            let site = json!({"name": format!("lt-site-{n:02}"), "parent_id": folder, "site": {}});
            sites.push(made(&api, "/api/v2/folders", &site).await?);
        }
    }
    // The map draws what has a role.
    let roles = match &campus {
        Some(_) => Some(Arc::new(roles(&api).await?)),
        None => None,
    };
    let limit = Arc::new(Semaphore::new(16));
    let mut tasks = Vec::new();
    for n in 0..count {
        let (api, limit) = (api.clone(), limit.clone());
        let role = campus.as_ref().map(|c| c.role(n));
        let roles = roles.clone();
        let site = campus.as_ref().map(|c| c.site(n) as usize);
        let folder = site.and_then(|s| sites.get(s)).copied().unwrap_or(folder);
        tasks.push(tokio::spawn(async move {
            let _permit = limit.acquire_owned().await?;
            let host = made(
                &api,
                "/api/v2/hosts",
                &json!({"folder_id": folder, "name": format!("lt-sw-{n:04}"), "address": address(first, n)}),
            )
            .await?;
            if let Some((roles, name)) = roles.zip(role) {
                let choice = roles.1.get(name).ok_or_else(|| anyhow!("no role {name}"))?;
                let path = format!("/api/v2/hosts/{host}/tags/{}", roles.0);
                api.ok(Method::PUT, &path, Some(&json!({ "choice_id": choice })))
                    .await?;
            }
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

/// The id of the tag group "Role", and those of its choices.
async fn roles(api: &Api) -> Result<(i64, HashMap<String, i64>)> {
    let groups = api.ok(Method::GET, "/api/v2/tags/groups", None).await?;
    let mut all = groups.as_array().into_iter().flatten();
    let role = all
        .find(|g| g["name"] == "Role")
        .ok_or_else(|| anyhow!("no tag group Role"))?;
    let choices = role["choices"].as_array().into_iter().flatten();
    let choices = choices.filter_map(|c| Some((c["name"].as_str()?.to_owned(), c["id"].as_i64()?)));
    Ok((role["id"].as_i64().context("no id")?, choices.collect()))
}

async fn made(api: &Api, path: &str, body: &Value) -> Result<i64> {
    let v = api.ok(Method::POST, path, Some(body)).await?;
    v["id"].as_i64().ok_or_else(|| anyhow!("no id: {v}"))
}

/// Ids of what is called `name` in a list.
fn named(all: &Value, name: &str) -> impl Iterator<Item = i64> {
    let rows = all.as_array().into_iter().flatten();
    rows.filter(move |v| v["name"] == name)
        .filter_map(|v| v["id"].as_i64())
}

/// Removes the folder and its sites, after the hosts.
pub async fn cleanup(api: &Api) -> Result<()> {
    let all = api.ok(Method::GET, "/api/v2/folders", None).await?;
    let sites = (0..100).flat_map(|n| named(&all, &format!("lt-site-{n:02}")).collect::<Vec<_>>());
    for id in sites.chain(named(&all, NAME)) {
        api.ok(Method::DELETE, &format!("/api/v2/folders/{id}"), None)
            .await?;
    }
    println!("cleanup: removed the folder {NAME}; the credentials {NAME} and {SSH_NAME} are yours to delete");
    Ok(())
}
