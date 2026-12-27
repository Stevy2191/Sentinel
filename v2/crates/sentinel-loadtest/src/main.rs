//! Sentinel 2 load test harness (task G1). Its commands:
//!
//! - `targets`: TCP and HTTP responders for the checks to hit.
//! - `seed`: adds hosts named `lt-NNNN` and their services through the API.
//! - `push`: sends every push check its ping, on time.
//! - `report`: samples `GET /api/v2/system/health` (and the server's CPU
//!   and memory from `/proc`) into a CSV and prints a summary.
//! - `devices`: hundreds of simulated switches that answer SNMP.
//! - `seed-devices`: adds them as hosts named `lt-sw-NNNN`.
//! - `agents`: hundreds of made-up agents, with hours of kept reports.
//! - `cleanup`: removes the `lt-` hosts, and what `seed-devices` made.
//!
//! Run it only against a test server: it adds thousands of checks. How to
//! run a full test: `v2/docs/dev/load-test.md`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

mod agents;
mod devices;
mod stats;

const USAGE: &str = "\
Sentinel load test harness (run against a test server only)

  sentinel-loadtest targets [--bind 127.0.0.1] [--http-port 20999] [--tcp-base 21000] [--tcp-ports 100]
  sentinel-loadtest seed    --url URL --token TOKEN [--hosts 300] [--services 20000]
                            [--address 127.0.0.1] [--http-port 20999] [--tcp-base 21000] [--tcp-ports 100]
                            [--push-share 5] [--http-share 30] [--push-period 300] [--pushes pushes.txt] [--first 0]
  sentinel-loadtest devices [--devices 500] [--ports 50] [--bind 127.1.0.1] [--port 21610] [--dead 0]
                            [--delay-ms 2] [--stations 0] [--sites 10] [--moves 20] [--ssh-port 0]
                            [--stations-at 10.20.0.1]
  sentinel-loadtest seed-devices --url URL --token TOKEN [--devices 500] [--address 127.1.0.1] [--port 21610]
                            [--stations 0] [--sites 10] [--ssh-port 0]
  sentinel-loadtest agents  --url URL --install-token FILE [--agents 300] [--hours 0] [--minutes 60] [--every 30]
  sentinel-loadtest push    --url URL [--pushes pushes.txt] [--period 300]
  sentinel-loadtest report  --url URL --token TOKEN [--minutes 4320] [--every 60] [--pid PID] [--csv report.csv]
  sentinel-loadtest cleanup --url URL --token TOKEN

The token is an API token (sntl_...) of an account that can edit inventory;
report also needs Manage settings.
";

#[tokio::main]
async fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print!("{USAGE}");
        return Ok(());
    }
    let cmd = args.remove(0);
    let opts = Opts::parse(&args)?;
    match cmd.as_str() {
        "targets" => targets(&opts).await,
        "seed" => seed(&opts).await,
        "devices" => devices::serve(&opts).await,
        "seed-devices" => devices::seed(&opts).await,
        "agents" => agents::run(&opts).await,
        "push" => push(&opts).await,
        "report" => report(&opts).await,
        "cleanup" => cleanup(&opts).await,
        other => bail!("unknown command {other:?}\n\n{USAGE}"),
    }
}

/// `--name value` options.
struct Opts(HashMap<String, String>);

impl Opts {
    fn parse(args: &[String]) -> Result<Self> {
        let mut m = HashMap::new();
        let mut it = args.iter();
        while let Some(k) = it.next() {
            let Some(name) = k.strip_prefix("--") else {
                bail!("expected --option, got {k:?}");
            };
            let v = it.next().ok_or_else(|| anyhow!("--{name} needs a value"))?;
            m.insert(name.to_owned(), v.clone());
        }
        Ok(Self(m))
    }

    fn str(&self, k: &str, default: &str) -> String {
        self.0.get(k).cloned().unwrap_or_else(|| default.to_owned())
    }

    fn need(&self, k: &str) -> Result<String> {
        self.0
            .get(k)
            .cloned()
            .ok_or_else(|| anyhow!("--{k} is required\n\n{USAGE}"))
    }

    fn num(&self, k: &str, default: u64) -> Result<u64> {
        match self.0.get(k) {
            Some(v) => v.parse().with_context(|| format!("--{k} must be a number")),
            None => Ok(default),
        }
    }
}

// ---------------------------------------------------------------------------
// targets

async fn targets(o: &Opts) -> Result<()> {
    let bind = o.str("bind", "127.0.0.1");
    let http_port = o.num("http-port", 20_999)?;
    let tcp_base = o.num("tcp-base", 21_000)?;
    let tcp_ports = o.num("tcp-ports", 100)?;
    let served = Arc::new(AtomicU64::new(0));
    for p in tcp_base..tcp_base + tcp_ports {
        let l = tokio::net::TcpListener::bind((bind.as_str(), u16::try_from(p)?))
            .await
            .with_context(|| format!("listening on {bind}:{p}"))?;
        let served = served.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                served.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(async move {
                    let _ = s.write_all(b"220 sentinel-loadtest ready\r\n").await;
                    let _ = s.shutdown().await;
                });
            }
        });
    }
    let hits = served.clone();
    let app = axum::Router::new().route(
        "/t/{n}",
        axum::routing::get(move |axum::extract::Path(n): axum::extract::Path<u64>| {
            let hits = hits.clone();
            async move {
                hits.fetch_add(1, Ordering::Relaxed);
                // A little latency, spread by target, like real servers.
                tokio::time::sleep(Duration::from_millis(n % 50)).await;
                "ok"
            }
        }),
    );
    let l = tokio::net::TcpListener::bind((bind.as_str(), u16::try_from(http_port)?)).await?;
    println!(
        "targets: HTTP on http://{bind}:{http_port}/t/N, TCP on {bind}:{tcp_base}..{}",
        tcp_base + tcp_ports - 1
    );
    let count = served.clone();
    tokio::spawn(async move {
        let mut last = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let now = count.load(Ordering::Relaxed);
            println!("targets: {} connections in the last minute", now - last);
            last = now;
        }
    });
    axum::serve(l, app).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The API

#[derive(Clone)]
struct Api {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Api {
    fn new(url: &str, token: &str) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()?,
            base: url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
        })
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.token));
        if let Some(b) = body {
            req = req.header("Content-Type", "application/json").body(b.to_string());
        }
        let res = req.send().await?;
        let status = res.status().as_u16();
        let text = res.text().await?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    async fn ok(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value> {
        let (status, v) = self.call(method.clone(), path, body).await?;
        if !(200..300).contains(&status) {
            bail!("{method} {path}: HTTP {status}: {v}");
        }
        Ok(v)
    }
}

// ---------------------------------------------------------------------------
// seed

/// The service list for one host: (name, kind, params).
fn services_for(host: u64, count: u64, o: &SeedPlan) -> Vec<(String, &'static str, Value)> {
    let mut out = Vec::new();
    for i in 0..count {
        let slot = (host * count + i) % 100;
        let n = host * count + i;
        if slot < o.push_share {
            out.push((
                format!("push-{i:03}"),
                "push",
                json!({"period_seconds": o.push_period, "grace_seconds": 120}),
            ));
        } else if slot < o.push_share + o.http_share {
            out.push((
                format!("http-{i:03}"),
                "http",
                json!({"url": format!("http://{}:{}/t/{n}", o.address, o.http_port)}),
            ));
        } else {
            out.push((
                format!("tcp-{i:03}"),
                "tcp",
                json!({"port": o.tcp_base + n % o.tcp_ports, "expect": "220"}),
            ));
        }
    }
    out
}

struct SeedPlan {
    address: String,
    http_port: u64,
    tcp_base: u64,
    tcp_ports: u64,
    push_share: u64,
    http_share: u64,
    push_period: u64,
}

async fn seed(o: &Opts) -> Result<()> {
    let api = Api::new(&o.need("url")?, &o.need("token")?)?;
    let hosts = o.num("hosts", 300)?;
    let total = o.num("services", 20_000)?;
    let plan = SeedPlan {
        address: o.str("address", "127.0.0.1"),
        http_port: o.num("http-port", 20_999)?,
        tcp_base: o.num("tcp-base", 21_000)?,
        tcp_ports: o.num("tcp-ports", 100)?.max(1),
        push_share: o.num("push-share", 5)?,
        http_share: o.num("http-share", 30)?,
        push_period: o.num("push-period", 300)?,
    };
    if plan.push_share + plan.http_share > 100 {
        bail!("--push-share plus --http-share must be 100 or less");
    }
    let pushes_file = o.str("pushes", "pushes.txt");
    // Resume an interrupted seed: skip hosts before this number (push URLs
    // are appended to the file).
    let first = o.num("first", 0)?;
    let per_host = total.div_ceil(hosts.max(1));
    println!("seed: {hosts} hosts x {per_host} services at {}", plan.address);
    let started = Instant::now();
    let sem = Arc::new(Semaphore::new(16));
    let plan = Arc::new(plan);
    let mut tasks = Vec::new();
    for h in first..hosts {
        let api = api.clone();
        let sem = sem.clone();
        let plan = plan.clone();
        let count = per_host.min(total.saturating_sub(h * per_host));
        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await?;
            let host = api
                .ok(
                    reqwest::Method::POST,
                    "/api/v2/hosts",
                    Some(&json!({"folder_id": 1, "name": format!("lt-{h:04}"), "address": plan.address})),
                )
                .await?;
            let id = host["id"].as_i64().ok_or_else(|| anyhow!("no host id: {host}"))?;
            let mut paths = Vec::new();
            for (name, kind, params) in services_for(h, count, &plan) {
                let made = api
                    .ok(
                        reqwest::Method::POST,
                        &format!("/api/v2/hosts/{id}/services"),
                        Some(&json!({"name": name, "kind": kind, "params": params})),
                    )
                    .await?;
                if let Some(p) = made["push"]["path"].as_str() {
                    paths.push(p.to_owned());
                }
            }
            anyhow::Ok(paths)
        }));
    }
    let mut paths = Vec::new();
    for (i, t) in tasks.into_iter().enumerate() {
        paths.extend(t.await??);
        if (i + 1) % 25 == 0 {
            println!(
                "seed: {} hosts done ({:.0} s)",
                i + 1,
                started.elapsed().as_secs_f64()
            );
        }
    }
    let mut text = String::new();
    for p in &paths {
        writeln!(text, "{p}")?;
    }
    let mut f = tokio::fs::OpenOptions::new()
        .create(true)
        .append(first > 0)
        .write(true)
        .truncate(first == 0)
        .open(&pushes_file)
        .await?;
    f.write_all(text.as_bytes()).await?;
    println!(
        "seed: done in {:.0} s; {} push URLs written to {pushes_file} (they contain secrets: delete the file after the test)",
        started.elapsed().as_secs_f64(),
        paths.len()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// push

async fn push(o: &Opts) -> Result<()> {
    let base = o.need("url")?.trim_end_matches('/').to_owned();
    let file = o.str("pushes", "pushes.txt");
    let period = o.num("period", 300)?.max(10);
    let paths: Vec<String> = tokio::fs::read_to_string(&file)
        .await
        .with_context(|| format!("reading {file}"))?
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("/api/v2/push/"))
        .map(str::to_owned)
        .collect();
    if paths.is_empty() {
        bail!("no push URLs in {file}");
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    // Spread the pings over the period, one ping per URL per period, and
    // keep under the server's 30 pings a minute per URL.
    let gap = Duration::from_secs_f64(period as f64 / paths.len() as f64);
    println!(
        "push: {} URLs, every {period} s (one ping every {:.0} ms)",
        paths.len(),
        gap.as_secs_f64() * 1000.0
    );
    let failed = Arc::new(AtomicU64::new(0));
    let sent = Arc::new(AtomicU64::new(0));
    let mut every = tokio::time::interval(gap);
    let mut n: u64 = 0;
    loop {
        for p in &paths {
            every.tick().await;
            n += 1;
            let url = format!("{base}{p}?status=ok&msg=load+test&value={}", n % 100);
            let http = http.clone();
            let (failed, sent) = (failed.clone(), sent.clone());
            tokio::spawn(async move {
                match http.post(url).send().await {
                    Ok(r) if r.status().is_success() => sent.fetch_add(1, Ordering::Relaxed),
                    _ => failed.fetch_add(1, Ordering::Relaxed),
                };
            });
        }
        println!(
            "push: round done, {} sent, {} failed",
            sent.load(Ordering::Relaxed),
            failed.load(Ordering::Relaxed)
        );
    }
}

// ---------------------------------------------------------------------------
// report

async fn report(o: &Opts) -> Result<()> {
    let api = Api::new(&o.need("url")?, &o.need("token")?)?;
    let minutes = o.num("minutes", 72 * 60)?;
    let every = o.num("every", 60)?.max(5);
    let pid =
        o.0.get("pid")
            .map(|p| p.parse::<u32>())
            .transpose()
            .context("--pid")?;
    let csv = o.str("csv", "report.csv");
    let mut f = tokio::fs::File::create(&csv).await?;
    f.write_all(stats::Row::HEADER.as_bytes()).await?;
    let mut rows: Vec<stats::Row> = Vec::new();
    let mut proc_prev: Option<(f64, Instant)> = None;
    let end = Instant::now() + Duration::from_secs(minutes * 60);
    let mut tick = tokio::time::interval(Duration::from_secs(every));
    println!("report: sampling every {every} s for {minutes} min into {csv}");
    while Instant::now() < end {
        tick.tick().await;
        let h = match api.ok(reqwest::Method::GET, "/api/v2/system/health", None).await {
            Ok(h) => h,
            Err(e) => {
                eprintln!("report: {e}");
                continue;
            }
        };
        let (cpu, rss) = match pid {
            Some(p) => {
                let (secs, rss) = stats::proc_usage(p)?;
                let now = Instant::now();
                let cpu =
                    proc_prev.map(|(prev, at)| (secs - prev) * 100.0 / now.duration_since(at).as_secs_f64());
                proc_prev = Some((secs, now));
                (cpu, Some(rss))
            }
            None => (None, None),
        };
        let row = stats::Row::from_health(&h, cpu, rss);
        f.write_all(row.csv().as_bytes()).await?;
        f.flush().await?;
        rows.push(row);
    }
    println!("{}", stats::summary(&rows));
    Ok(())
}

// ---------------------------------------------------------------------------
// cleanup

async fn cleanup(o: &Opts) -> Result<()> {
    let api = Api::new(&o.need("url")?, &o.need("token")?)?;
    let hosts = api.ok(reqwest::Method::GET, "/api/v2/hosts?q=lt-", None).await?;
    let ids: Vec<i64> = hosts
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|h| h["name"].as_str().is_some_and(|n| n.starts_with("lt-")))
                .filter_map(|h| h["id"].as_i64())
                .collect()
        })
        .unwrap_or_default();
    for id in &ids {
        api.ok(reqwest::Method::DELETE, &format!("/api/v2/hosts/{id}"), None)
            .await?;
    }
    println!("cleanup: removed {} hosts", ids.len());
    devices::cleanup(&api).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mix_follows_the_shares() {
        let plan = SeedPlan {
            address: "127.0.0.1".to_owned(),
            http_port: 20_999,
            tcp_base: 21_000,
            tcp_ports: 100,
            push_share: 5,
            http_share: 30,
            push_period: 300,
        };
        let all: Vec<_> = (0..300).flat_map(|h| services_for(h, 67, &plan)).collect();
        let count = |k: &str| all.iter().filter(|s| s.1 == k).count();
        assert_eq!(all.len(), 20_100);
        assert!((900..1110).contains(&count("push")), "{}", count("push"));
        assert!((5900..6200).contains(&count("http")), "{}", count("http"));
        let names: std::collections::HashSet<_> =
            services_for(7, 67, &plan).into_iter().map(|s| s.0).collect();
        assert_eq!(names.len(), 67, "names are unique per host");
        assert!(
            all.iter()
                .all(|s| s.2["port"].as_u64().is_none_or(|p| (21_000..21_100).contains(&p)))
        );
    }

    #[test]
    fn options() -> Result<()> {
        let o = Opts::parse(&["--hosts".to_owned(), "5".to_owned()])?;
        assert_eq!(o.num("hosts", 300)?, 5);
        assert_eq!(o.num("services", 20_000)?, 20_000);
        assert!(Opts::parse(&["hosts".to_owned()]).is_err());
        assert!(Opts::parse(&["--hosts".to_owned()]).is_err());
        Ok(())
    }
}
