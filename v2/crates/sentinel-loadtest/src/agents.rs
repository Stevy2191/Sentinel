//! `agents`: hundreds of made-up agents that enroll, report, keep a request
//! waiting, and bring hours of kept reports (phase 5, B7). They speak as the
//! real one does, with keys of their own, but measure nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use sentinel_core::agent::catalog::{self, Metric};
use sentinel_core::agent::frame::{KeyPair, PublicKey, Stamp, Unverified, open_answer, seal};
use sentinel_core::agent::messages::{
    Answer, Ask, Average, Enroll, HOLD_SECONDS, Is, Late, Machine, Os, Own, Pace, Report, Value, Wait,
};
use sentinel_core::agent::token::InstallToken;

use crate::Opts;

/// Enrolling is spread over this long, and so are the first reports.
const SPREAD: Duration = Duration::from_secs(30);

/// What the graphs keep of a server with three file systems, two disks and two
/// network cards.
const TYPICAL: [(&[Metric], &[&str]); 4] = [
    (
        &[
            catalog::CPU,
            catalog::CPU_IOWAIT,
            catalog::CPU_STEAL,
            catalog::LOAD_5,
            catalog::MEMORY,
            catalog::SWAP,
            catalog::PROCESSES,
        ],
        &[""],
    ),
    (&[catalog::STORAGE, catalog::INODES], &["/", "/home", "/srv"]),
    (
        &[
            catalog::DISK_READ,
            catalog::DISK_WRITE,
            catalog::DISK_BUSY,
            catalog::DISK_DELAY,
        ],
        &["sda", "sdb"],
    ),
    (
        &[
            catalog::NETWORK_IN,
            catalog::NETWORK_OUT,
            catalog::NETWORK_ERRORS,
            catalog::NETWORK_DROPPED,
        ],
        &["eth0", "eth1"],
    ),
];

pub async fn run(o: &Opts) -> Result<()> {
    let url = format!("{}/api/v2/agent", o.need("url")?.trim_end_matches('/'));
    let file = o.need("install-token")?;
    let token = tokio::fs::read_to_string(&file)
        .await
        .with_context(|| format!("reading {file}"))?
        .trim()
        .to_owned();
    let server = token
        .parse::<InstallToken>()
        .map_err(|_| anyhow!("{file} has no install token"))?
        .server;
    let agents = o.num("agents", 300)?.clamp(1, 1_000);
    let minutes = o.num("minutes", 60)?;
    let kept = o.num("hours", 0)?.min(24) * 60;
    let every = Duration::from_secs(o.num("every", 30)?.max(10));
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(65))
        .build()?;

    let all = Arc::new(Counts::default());
    all.kept.store(agents * kept, Ordering::Relaxed);
    println!(
        "agents: {agents}, a report every {} s, {kept} kept reports each",
        every.as_secs()
    );
    for n in 0..agents {
        let agent = Agent {
            http: http.clone(),
            url: url.clone(),
            server,
            key: KeyPair::generate()?,
            n,
            number: 0,
            counts: all.clone(),
        };
        let token = token.clone();
        let wait = SPREAD.mul_f64(n as f64 / agents as f64);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let counts = agent.counts.clone();
            if let Err(e) = agent.work(token, kept, every).await {
                counts.failed.fetch_add(1, Ordering::Relaxed);
                eprintln!("agent {n} stopped: {e:#}");
            }
        });
    }

    let start = Instant::now();
    let mut caught_up = None;
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.tick().await;
    loop {
        tick.tick().await;
        let up = start.elapsed();
        println!("{:>5} s  {}", up.as_secs(), all.line());
        if caught_up.is_none() && all.kept.load(Ordering::Relaxed) == 0 {
            caught_up = Some(up);
        }
        if up >= Duration::from_secs(minutes * 60) {
            break;
        }
    }
    if kept > 0 {
        match caught_up {
            Some(t) => println!("all kept reports were in after {} s", t.as_secs()),
            None => println!("not all kept reports are in yet"),
        }
    }
    if all.failed.load(Ordering::Relaxed) > 0 {
        bail!("some agents stopped");
    }
    Ok(())
}

#[derive(Default)]
struct Counts {
    enrolled: AtomicU64,
    reports: AtomicU64,
    late: AtomicU64,
    /// Still to send.
    kept: AtomicU64,
    waits: AtomicU64,
    /// Answers "not now".
    later: AtomicU64,
    /// No answer, or one that was not signed.
    lost: AtomicU64,
    /// Agents that gave up.
    failed: AtomicU64,
    /// How long reports took since the last line.
    took: Mutex<Vec<Duration>>,
    took_late: Mutex<Vec<Duration>>,
}

impl Counts {
    fn line(&self) -> String {
        let n = |c: &AtomicU64| c.load(Ordering::Relaxed);
        format!(
            "enrolled {}, reports {} ({}), kept ones sent {} ({}), left {}, waits {}, not now {}, lost {}",
            n(&self.enrolled),
            n(&self.reports),
            times(&self.took),
            n(&self.late),
            times(&self.took_late),
            n(&self.kept),
            n(&self.waits),
            n(&self.later),
            n(&self.lost),
        )
    }
}

/// `p50 3 ms, p99 20 ms`, and forgets them.
fn times(took: &Mutex<Vec<Duration>>) -> String {
    let mut took = std::mem::take(&mut *took.lock().unwrap_or_else(PoisonError::into_inner));
    took.sort_unstable();
    let at = |share: usize| took.get(took.len() * share / 100).map_or(0, Duration::as_millis);
    format!("p50 {} ms, p99 {} ms", at(50), at(99))
}

struct Agent {
    http: reqwest::Client,
    url: String,
    server: PublicKey,
    key: KeyPair,
    n: u64,
    number: u64,
    counts: Arc<Counts>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl Agent {
    async fn work(mut self, token: String, kept: u64, every: Duration) -> Result<()> {
        let hello = Enroll {
            token: Some(token),
            version: "0.0.0-loadtest".into(),
            copied: false,
            program: None,
            update_failed: None,
            machine: self.machine(),
        };
        let mut took = Duration::ZERO;
        let settings = loop {
            match self.say(&hello, &mut took).await {
                Some(Answer::Ok(enrolled)) => break enrolled.settings.version,
                Some(Answer::Later { seconds }) => pause(seconds).await,
                Some(other) => bail!("not let in: {other:?}"),
                None => pause(5).await,
            }
        };
        self.counts.enrolled.fetch_add(1, Ordering::Relaxed);

        let listener = Agent {
            http: self.http.clone(),
            url: self.url.clone(),
            server: self.server,
            key: KeyPair::from_secret(&self.key.secret()),
            n: self.n,
            number: 0,
            counts: self.counts.clone(),
        };
        tokio::spawn(listener.listen(settings));

        let start = now();
        let mut left = kept;
        let mut due = tokio::time::interval(every);
        let mut minute = Instant::now();
        // When, and how many.
        let mut next: Option<(tokio::time::Instant, u32)> = None;
        loop {
            let at = next.map_or_else(|| tokio::time::Instant::now() + every, |(at, _)| at);
            tokio::select! {
                _ = due.tick() => {
                    let with_minute = minute.elapsed() >= Duration::from_secs(60);
                    if with_minute {
                        minute = Instant::now();
                    }
                    let waiting = u32::try_from(left).unwrap_or(u32::MAX);
                    let report = self.report(now(), with_minute, waiting);
                    if let Some(Answer::Ok(taken)) = self.timed(&report, false).await {
                        self.counts.reports.fetch_add(1, Ordering::Relaxed);
                        if next.is_none() {
                            next = later(taken.late, left);
                        }
                    }
                }
                () = tokio::time::sleep_until(at), if next.is_some() => {
                    let most = next.take().map_or(0, |(_, most)| u64::from(most)).min(left);
                    // Oldest first, one a minute up to when it started.
                    let ago = |i: u64| start - i64::try_from((left - i) * 60_000).unwrap_or(0);
                    let reports = (0..most).map(|i| self.report(ago(i), true, 0)).collect();
                    if let Some(Answer::Ok(taken)) = self.timed(&Late { reports }, true).await {
                        left -= most;
                        self.counts.late.fetch_add(most, Ordering::Relaxed);
                        self.counts.kept.fetch_sub(most, Ordering::Relaxed);
                        next = later(taken.late, left);
                    }
                }
            }
        }
    }

    /// Keeps a request waiting.
    async fn listen(mut self, mut settings: u64) {
        loop {
            let asks = Wait {
                settings,
                seconds: HOLD_SECONDS,
            };
            let mut took = Duration::ZERO;
            match self.say(&asks, &mut took).await {
                Some(Answer::Ok(to_do)) => {
                    self.counts.waits.fetch_add(1, Ordering::Relaxed);
                    settings = to_do.settings.map_or(settings, |s| s.version);
                    pause(1).await;
                }
                _ => pause(5).await,
            }
        }
    }

    async fn timed<A: Ask>(&mut self, message: &A, late: bool) -> Option<Answer<A::Reply>> {
        let mut took = Duration::ZERO;
        let answer = self.say(message, &mut took).await;
        let all = if late {
            &self.counts.took_late
        } else {
            &self.counts.took
        };
        all.lock().unwrap_or_else(PoisonError::into_inner).push(took);
        answer
    }

    /// Sends a message. `None` when no good answer came.
    async fn say<A: Ask>(&mut self, message: &A, took: &mut Duration) -> Option<Answer<A::Reply>> {
        let time = now();
        self.number = time.cast_unsigned().max(self.number + 1);
        let stamp = Stamp {
            run: self.n + 1,
            number: self.number,
            time,
        };
        let sent = Instant::now();
        let answer = self.exchange(stamp, message).await;
        *took = sent.elapsed();
        match answer {
            Ok(answer) => {
                if matches!(answer, Answer::Later { .. }) {
                    self.counts.later.fetch_add(1, Ordering::Relaxed);
                }
                Some(answer)
            }
            Err(e) => {
                if self.counts.lost.fetch_add(1, Ordering::Relaxed) == 0 {
                    eprintln!("first message without an answer: {e:#}");
                }
                None
            }
        }
    }

    async fn exchange<A: Ask>(&self, stamp: Stamp, message: &A) -> Result<Answer<A::Reply>> {
        let frame = seal(&self.key, &self.server, stamp, message)?;
        let asked = *Unverified::parse(&frame)?.claims();
        let answer = self
            .http
            .post(&self.url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(frame)
            .send()
            .await?;
        let answer = answer.error_for_status()?.bytes().await?;
        Ok(open_answer::<A>(&answer, &self.server, &asked)?.1)
    }

    fn machine(&self) -> Machine {
        Machine {
            hostname: format!("lt-agent-{:04}", self.n),
            os: Os::Linux,
            os_name: "Load test".into(),
            kernel: "0".into(),
            arch: "x86_64".into(),
            uuid: Some(format!("00000000-0000-4000-9000-{:012x}", self.n + 1)),
            macs: Vec::new(),
            address: None,
        }
    }

    /// Numbers that move, so that they compress as real ones do.
    fn report(&self, at: i64, minute: bool, waiting: u32) -> Report {
        let seed = at / 60_000 + i64::try_from(self.n).unwrap_or(0) * 7;
        let percent = (seed as f64 / 9.0).sin().mul_add(30.0, 40.0) + (seed % 7) as f64 / 3.0;
        let values = || {
            TYPICAL.iter().flat_map(|(metrics, which)| {
                metrics
                    .iter()
                    .flat_map(move |m| which.iter().map(move |i| (m, *i)))
            })
        };
        // What is not a share is large, as bytes a second are.
        let of = |m: &Metric| if m.unit == "%" { percent } else { percent * 1e5 };
        let average = |(m, instance): (&Metric, &str)| Average {
            metric: m.name.into(),
            instance: instance.into(),
            average: of(m),
            highest: m.highest.map(|_| percent + 12.0),
        };
        let value = |(m, instance): (&Metric, &str)| Value {
            metric: m.name.into(),
            instance: instance.into(),
            is: Is::Number(of(m)),
        };
        Report {
            at,
            values: values().map(value).collect(),
            minute: if minute {
                values().map(average).collect()
            } else {
                Vec::new()
            },
            agent: Own {
                cpu_percent: 0.1,
                memory_bytes: 9_000_000,
                waiting,
            },
        }
    }
}

fn later(pace: Pace, left: u64) -> Option<(tokio::time::Instant, u32)> {
    let at = tokio::time::Instant::now() + Duration::from_secs(pace.seconds.into());
    (left > 0 && pace.reports > 0).then_some((at, pace.reports))
}

async fn pause(seconds: u32) {
    tokio::time::sleep(Duration::from_secs(seconds.into())).await;
}
