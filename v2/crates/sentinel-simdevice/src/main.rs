//! `simdevice`: serves simulated devices, records real ones, checks recordings.

use std::io::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, bail};
use async_snmp::{Auth, AuthProtocol, Client, Oid, PrivProtocol, Retry, UsmConfig, WalkOptions};
use sentinel_simdevice::device::{Cell, Tree};
use sentinel_simdevice::directory::{World, serve_directory_at};
use sentinel_simdevice::ssh::{host_key, serve_ssh_at};
use sentinel_simdevice::{Access, Cli, Device, scrub, serve, snmprec};

const USAGE: &str = "usage:
  simdevice serve ADDRESS:PORT FILE.snmprec...   each file on the next address; community \"public\"
  simdevice record HOST[:PORT] FILE.snmprec [--keep OID]... [--under OID]...
      walks a device and writes what it says without anything private.
      The sign-in comes from the environment: SNMP_COMMUNITY, or SNMP_USER with
      SNMP_AUTH (SHA-256) and SNMP_AUTH_PASSWORD, SNMP_PRIV (AES-128) and SNMP_PRIV_PASSWORD.
      --keep: a vendor's text column that may stay as it is (look at it first)
      --under: walk only this (default: everything standard, and the vendor's own)
  simdevice ssh ADDRESS:PORT cisco|fortigate|fortiswitch|edgeswitch FILE.txt
      a command line to sign in to, as sentinel with example-password. It shows
      the file as its configuration, also after the file changes; without the
      file it writes a made-up one there first
  simdevice directory 127.0.0.1:PORT CA-FILE
      a pretend Active Directory, reached as localhost:PORT. svc-sentinel with
      look-only reads it; the password of the others is their name and
      -password. The certificate of its authority is written to CA-FILE
  simdevice check FILE.snmprec...                says what looks private";

/// Values a recording may have at most.
const LIMIT: usize = 200_000;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["serve", addr, files @ ..] if !files.is_empty() => serve_files(addr, files).await,
        ["ssh", addr, kind, file] => ssh(addr, kind, file).await,
        ["directory", addr, ca] => directory(addr, ca).await,
        ["record", host, file, options @ ..] => record(host, file, options).await,
        ["check", files @ ..] if !files.is_empty() => check(files),
        _ => bail!("{USAGE}"),
    }
}

async fn ssh(addr: &str, kind: &str, file: &str) -> anyhow::Result<()> {
    let addr: SocketAddr = addr.parse().context("ADDRESS:PORT")?;
    let device = match kind {
        "cisco" => Cli::cisco(),
        "fortigate" => Cli::fortigate(),
        "fortiswitch" => Cli::fortiswitch(),
        "edgeswitch" => Cli::edgeswitch(),
        _ => bail!("{USAGE}"),
    };
    if !std::path::Path::new(file).exists() {
        std::fs::write(file, &device.config).with_context(|| file.to_owned())?;
    }
    let on = serve_ssh_at(device, host_key(false)?, addr).await?;
    println!("{} {file}", on.addr);
    let mut every = tokio::time::interval(Duration::from_millis(200));
    loop {
        tokio::select! {
            _ = every.tick() => {
                let text = std::fs::read_to_string(file).with_context(|| file.to_owned())?;
                on.device.lock().map_err(|_| anyhow::anyhow!("the device fell over"))?.config = text;
            }
            end = tokio::signal::ctrl_c() => return Ok(end?),
        }
    }
}

async fn directory(addr: &str, ca: &str) -> anyhow::Result<()> {
    let on = serve_directory_at(addr.parse().context("ADDRESS:PORT")?, World::example()).await?;
    std::fs::write(ca, &on.ca).with_context(|| ca.to_owned())?;
    println!("{} {ca}", on.server);
    Ok(tokio::signal::ctrl_c().await?)
}

async fn serve_files(addr: &str, files: &[&str]) -> anyhow::Result<()> {
    let first: SocketAddr = addr.parse().context("ADDRESS:PORT")?;
    let mut all = Vec::new();
    for (n, file) in files.iter().enumerate() {
        let text = std::fs::read_to_string(file).with_context(|| (*file).to_owned())?;
        let ip = match first.ip() {
            IpAddr::V4(a) => IpAddr::V4((u32::from(a) + u32::try_from(n)?).into()),
            IpAddr::V6(a) => IpAddr::V6((u128::from(a) + n as u128).into()),
        };
        let device = Device::from_text(&text).with_context(|| (*file).to_owned())?;
        let s = serve(
            SocketAddr::new(ip, first.port()),
            device,
            Access::community("public"),
        )
        .await?;
        println!("{} {file}", s.addr);
        all.push(s);
    }
    tokio::signal::ctrl_c().await?;
    Ok(())
}

fn login() -> anyhow::Result<Auth> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let Some(user) = var("SNMP_USER") {
        let auth: AuthProtocol = var("SNMP_AUTH").unwrap_or_else(|| "SHA-256".to_owned()).parse()?;
        let secret = var("SNMP_AUTH_PASSWORD").context("SNMP_AUTH_PASSWORD is not set")?;
        let config = UsmConfig::new(user);
        return Ok(match var("SNMP_PRIV_PASSWORD") {
            Some(p) => {
                let privacy: PrivProtocol =
                    var("SNMP_PRIV").unwrap_or_else(|| "AES-128".to_owned()).parse()?;
                config.auth_priv(auth, secret, privacy, p)?.into()
            }
            None => config.auth(auth, secret)?.into(),
        });
    }
    Ok(Auth::v2c(var("SNMP_COMMUNITY").context(
        "set SNMP_COMMUNITY, or SNMP_USER and its passwords, in the environment",
    )?))
}

async fn record(host: &str, file: &str, options: &[&str]) -> anyhow::Result<()> {
    let (mut keep, mut roots) = (Vec::new(), Vec::new());
    for pair in options.chunks(2) {
        match pair {
            ["--keep", oid] => keep.push(Oid::parse(oid)?),
            ["--under", oid] => roots.push(Oid::parse(oid)?),
            _ => bail!("{USAGE}"),
        }
    }
    if roots.is_empty() {
        for r in ["1.0.8802.1.1.2", "1.3.6.1.2.1", "1.3.6.1.4.1"] {
            roots.push(Oid::parse(r)?);
        }
    }
    let host = if host.contains(':') {
        host.to_owned()
    } else {
        format!("{host}:161")
    };
    let client = Client::builder(host.as_str(), login()?)
        .request_timeout(Duration::from_secs(5))
        .retry(Retry::fixed(2, Duration::ZERO)?)
        .walk_options(WalkOptions {
            max_repetitions: 20,
            result_limit: Some(LIMIT),
            ..WalkOptions::default()
        })
        .connect()
        .await?;
    let mut tree = Tree::new();
    for root in roots {
        let mut walk = client.walk(root.clone())?;
        while let Some(next) = walk.next().await {
            match next {
                Ok(v) => {
                    tree.insert(v.oid, Cell::Fixed(v.value));
                }
                // What was read so far is still worth having.
                Err(e) => {
                    eprintln!("{root}: stopped: {e}");
                    break;
                }
            }
        }
        eprintln!("{root}: {} values so far", tree.len());
    }
    let clean = scrub::scrub(&tree, &keep);
    let left = scrub::findings(&clean);
    if !left.is_empty() {
        bail!("not written, this still looks private:\n{}", left.join("\n"));
    }
    let mut out = std::fs::File::create_new(file).with_context(|| file.to_owned())?;
    for (oid, cell) in &clean {
        if let Cell::Fixed(v) = cell
            && let Some(line) = snmprec::line(oid, v)
        {
            writeln!(out, "{line}")?;
        }
    }
    println!(
        "{} values in {file}. Read it through before you share it.",
        clean.len()
    );
    Ok(())
}

fn check(files: &[&str]) -> anyhow::Result<()> {
    let mut bad = 0;
    for file in files {
        let rec = snmprec::parse(&std::fs::read_to_string(file)?).with_context(|| (*file).to_owned())?;
        for f in scrub::findings(&rec.tree) {
            println!("{file}: {f}");
            bad += 1;
        }
    }
    if bad > 0 {
        bail!("{bad} values look private");
    }
    Ok(())
}
