//! Runs a job, and writes down what it finds while it goes on.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sentinel_probes::cert::{self, CertOptions};
use sentinel_probes::dns::{self, DnsQuery};
use sentinel_probes::icmp::{PingOptions, Pinger};
use sentinel_probes::tcp::{self, TcpError, TcpOptions, printable};
use sentinel_probes::trace::{self, Hop, TraceOptions};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

use super::found::{CertificateFound, Found, PathStep, PingAnswer, PortFound};
use super::job::{Job, With};

/// Waits this long for each answer.
const ANSWER: Duration = Duration::from_secs(2);
/// Connects to this many ports at once.
const PORTS_AT_ONCE: usize = 50;
/// Different routers that a step remembers.
const MOST_ROUTERS: usize = 4;

/// What is found so far, for those who look.
pub type Shared = Arc<Mutex<Found>>;

/// Whom to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whom {
    /// The address; for DNS the server, if one was named.
    pub address: Option<IpAddr>,
    /// The DNS name; for DNS what is looked up.
    pub name: Option<String>,
}

/// What a job has found before it starts.
pub fn nothing(job: &Job, whom: &Whom) -> Found {
    match job {
        Job::Ping { count, .. } => Found::Ping {
            asked: *count,
            answers: Vec::new(),
            said: String::new(),
        },
        Job::Path { rounds, .. } => Found::Path {
            reached: false,
            rounds: 0,
            asked: rounds.unwrap_or(0),
            steps: Vec::new(),
            names: BTreeMap::new(),
            said: String::new(),
        },
        Job::Dns { .. } => Found::Dns {
            name: whom.name.clone().unwrap_or_default(),
            answers: Vec::new(),
            ms: None,
        },
        Job::Ports(ports) => Found::Ports {
            asked: u16::try_from(ports.len()).unwrap_or(u16::MAX),
            ports: Vec::new(),
        },
        Job::Certificate(_) => Found::Certificate { certificate: None },
    }
}

pub(super) fn change(found: &Shared, f: impl FnOnce(&mut Found)) {
    f(&mut found.lock().unwrap_or_else(PoisonError::into_inner));
}

/// Runs a job to its end.
///
/// # Errors
/// Why nothing could be found, in words for people.
pub async fn run(job: Job, whom: Whom, found: Shared) -> Result<(), String> {
    if let Job::Dns { record } = &job {
        return look_up(record, whom, &found).await;
    }
    let address = whom.address.ok_or("There is no address to ask.")?;
    match job {
        Job::Ping { count, every, size } => ping(address, count, every, size, &found).await,
        Job::Path {
            with, rounds: None, ..
        } => traceroute(address, with, &found).await,
        Job::Path {
            with,
            rounds: Some(rounds),
            every,
        } => mtr(address, with, rounds, every, &found).await,
        Job::Ports(ports) => connect(address, ports, &found).await,
        Job::Certificate(port) => certificate(address, whom.name.as_deref(), port, &found).await,
        Job::Dns { .. } => Ok(()),
    }
}

async fn ping(
    address: IpAddr,
    count: u16,
    every: Duration,
    size: usize,
    found: &Shared,
) -> Result<(), String> {
    let pinger = Arc::new(Pinger::new());
    let options = PingOptions {
        count: 1,
        gap: Duration::ZERO,
        timeout: ANSWER,
        size,
    };
    let mut tasks = JoinSet::new();
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut sent = 0;
    while sent < count || !tasks.is_empty() {
        tokio::select! {
            _ = tick.tick(), if sent < count => {
                sent += 1;
                let (pinger, n) = (Arc::clone(&pinger), sent);
                tasks.spawn(async move { (n, pinger.ping(address, options).await) });
            }
            Some(done) = tasks.join_next() => {
                let (n, report) = done.map_err(|e| e.to_string())?;
                let ms = report.map_err(|e| e.to_string())?.rtts.first().copied();
                change(found, |f| if let Found::Ping { answers, .. } = f {
                    let at = answers.partition_point(|a| a.n < n);
                    answers.insert(at, PingAnswer { n, ms });
                });
            }
        }
    }
    Ok(())
}

fn not_sent(e: &std::io::Error) -> String {
    format!("The packets could not be sent: {e}.")
}

async fn traceroute(address: IpAddr, with: With, found: &Shared) -> Result<(), String> {
    let options = TraceOptions {
        packets: with.into(),
        ..TraceOptions::default()
    };
    let tries = usize::from(options.tries);
    let shown = Arc::clone(found);
    let report = trace::trace_with(address, options, move |hops| {
        change(&shown, |f| {
            if let Found::Path { steps, .. } = f {
                *steps = hops.iter().map(|h| step(h, tries)).collect();
            }
        });
    })
    .await
    .map_err(|e| not_sent(&e))?;
    let addresses: Vec<IpAddr> = report.hops.iter().filter_map(|h| h.address).collect();
    change(found, |f| {
        if let Found::Path { steps, reached, .. } = f {
            *steps = report.hops.iter().map(|h| step(h, tries)).collect();
            *reached = report.reached;
        }
    });
    name(addresses, found).await;
    Ok(())
}

fn step(hop: &Hop, tries: usize) -> PathStep {
    let mut times_ms: Vec<Option<f64>> = hop.times_ms.iter().copied().map(Some).collect();
    times_ms.resize(tries.max(times_ms.len()), None);
    PathStep {
        number: hop.number,
        addresses: hop.address.iter().map(ToString::to_string).collect(),
        times_ms,
    }
}

async fn mtr(
    address: IpAddr,
    with: With,
    rounds: u16,
    every: Duration,
    found: &Shared,
) -> Result<(), String> {
    // How far it is. These packets do not count.
    let options = TraceOptions {
        packets: with.into(),
        tries: 2,
        ..TraceOptions::default()
    };
    let first = trace::trace(address, options).await.map_err(|e| not_sent(&e))?;
    let far = u8::try_from(first.hops.len()).unwrap_or(30);
    if far == 0 {
        return Err(
            "Nothing on the way answered. A firewall may drop these packets; try the other kind.".to_owned(),
        );
    }
    change(found, |f| {
        if let Found::Path { steps, .. } = f {
            *steps = first
                .hops
                .iter()
                .map(|h| PathStep {
                    times_ms: Vec::new(),
                    ..step(h, 0)
                })
                .collect();
        }
    });
    let addresses = first.hops.iter().filter_map(|h| h.address).collect();
    let watch = async {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        for n in 0..rounds {
            tick.tick().await;
            let answers = trace::round(address, far, with.into(), n, ANSWER)
                .await
                .map_err(|e| not_sent(&e))?;
            change(found, |f| add_round(f, address, &answers));
        }
        Ok(())
    };
    let (done, ()) = tokio::join!(watch, name(addresses, found));
    done
}

/// Adds the answers of a round to the steps.
fn add_round(found: &mut Found, target: IpAddr, answers: &[Option<trace::Answer>]) {
    let Found::Path {
        reached,
        rounds,
        steps,
        ..
    } = found
    else {
        return;
    };
    *rounds += 1;
    for (step, answer) in steps.iter_mut().zip(answers) {
        step.times_ms.push(answer.map(|a| a.ms));
        if let Some(a) = answer {
            let from = a.from.to_string();
            step.addresses.retain(|b| *b != from);
            step.addresses.insert(0, from);
            step.addresses.truncate(MOST_ROUTERS);
        }
    }
    // Packets that may go farther than the target end there too.
    if let Some(end) = answers.iter().position(|a| a.is_some_and(|a| a.from == target)) {
        *reached = true;
        steps.truncate(end + 1);
    }
}

/// Asks the server's own DNS for the names of the steps.
pub(super) async fn name(addresses: Vec<IpAddr>, found: &Shared) {
    let mut tasks = JoinSet::new();
    for address in addresses {
        tasks.spawn(async move {
            let query = DnsQuery {
                name: address.to_string(),
                rtype: dns::record_type("PTR")?,
                server: None,
                timeout: ANSWER,
            };
            let name = dns::lookup(&query).await.ok()?.answers.into_iter().next()?;
            Some((address.to_string(), printable(name.as_bytes(), 253)))
        });
    }
    while let Some(done) = tasks.join_next().await {
        if let Ok(Some((address, name))) = done {
            change(found, |f| {
                if let Found::Path { names, .. } = f {
                    names.insert(address, name);
                }
            });
        }
    }
}

async fn look_up(record: &str, whom: Whom, found: &Shared) -> Result<(), String> {
    let query = DnsQuery {
        name: whom.name.unwrap_or_default(),
        rtype: dns::record_type(record).ok_or("There is no such record type.")?,
        server: whom.address.map(|a| SocketAddr::new(a, 53)),
        timeout: Duration::from_secs(5),
    };
    let report = dns::lookup(&query).await.map_err(|e| format!("{e}."))?;
    change(found, |f| {
        *f = Found::Dns {
            name: report.name,
            answers: report
                .answers
                .iter()
                .take(200)
                .map(|a| printable(a.as_bytes(), 1000))
                .collect(),
            ms: Some(report.response_ms),
        }
    });
    Ok(())
}

async fn connect(address: IpAddr, ports: Vec<u16>, found: &Shared) -> Result<(), String> {
    let mut left = ports.into_iter();
    let mut tasks = JoinSet::new();
    loop {
        while tasks.len() < PORTS_AT_ONCE {
            let Some(port) = left.next() else { break };
            tasks.spawn(async move {
                (
                    port,
                    tcp::check(address, None, &TcpOptions::new(port, ANSWER)).await,
                )
            });
        }
        let Some(done) = tasks.join_next().await else {
            return Ok(());
        };
        let (port, result) = done.map_err(|e| e.to_string())?;
        let (state, ms) = match result {
            Ok(r) => ("open", Some(r.connect_ms)),
            Err(TcpError::Refused(_)) => ("closed", None),
            Err(TcpError::Timeout { .. } | TcpError::Tls { .. }) => ("silent", None),
            Err(TcpError::Network { reason, .. }) => {
                // The same for every port: no way there.
                return Err(format!("{address} cannot be reached: {reason}"));
            }
        };
        change(found, |f| {
            if let Found::Ports { ports, .. } = f {
                let at = ports.partition_point(|p| p.port < port);
                let state = state.to_owned();
                ports.insert(at, PortFound { port, state, ms });
            }
        });
    }
}

async fn certificate(address: IpAddr, name: Option<&str>, port: u16, found: &Shared) -> Result<(), String> {
    let options = CertOptions::new(port, Duration::from_secs(10));
    let r = cert::check(address, name, &options)
        .await
        .map_err(|e| e.to_string())?;
    let text = |t: &str| printable(t.as_bytes(), 300);
    let certificate = CertificateFound {
        name: text(&r.name),
        problem: r.chain_error.as_deref().map(text),
        protocol: r.protocol.clone(),
        ms: r.handshake_ms,
        subject: text(&r.subject),
        issuer: text(&r.issuer),
        names: r.names.iter().take(100).map(|n| text(n)).collect(),
        not_before: r.not_before,
        not_after: r.not_after,
        key: r.key.clone(),
        signature: r.signature.clone(),
        weak: r.weak.clone(),
        sent: r.chain_len,
    };
    change(found, |f| {
        *f = Found::Certificate {
            certificate: Some(certificate),
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use sentinel_probes::trace::Answer;

    use super::*;

    #[test]
    fn rounds_add_up_and_end_at_the_target() {
        let target = IpAddr::from([10, 20, 9, 9]);
        let from = |last: u8, ms: f64| {
            Some(Answer {
                from: IpAddr::from([10, 20, 0, last]),
                last: false,
                ms,
            })
        };
        let there = Some(Answer {
            from: target,
            last: true,
            ms: 9.0,
        });
        let step = |number| PathStep {
            number,
            addresses: Vec::new(),
            times_ms: Vec::new(),
        };
        let mut found = Found::Path {
            reached: false,
            rounds: 0,
            asked: 3,
            steps: (1..=4).map(step).collect(),
            names: BTreeMap::new(),
            said: String::new(),
        };
        add_round(&mut found, target, &[from(1, 1.0), None, None, there]);
        add_round(&mut found, target, &[from(2, 2.0), from(7, 3.0), there, there]);
        add_round(&mut found, target, &[from(1, 1.5), None, None]);
        let Found::Path {
            reached,
            rounds,
            steps,
            ..
        } = found
        else {
            panic!("a path");
        };
        assert!(reached);
        assert_eq!((rounds, steps.len()), (3, 3));
        assert_eq!(steps[0].addresses, ["10.20.0.1", "10.20.0.2"]);
        assert_eq!(steps[1].times_ms, [None, Some(3.0), None]);
        assert_eq!(steps[2].times_ms, [None, Some(9.0), None]);
    }

    #[tokio::test]
    async fn ports_of_this_computer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let open = listener.local_addr().expect("its address").port();
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let closed = gone.local_addr().expect("its address").port();
        drop(gone);
        let job = Job::Ports(vec![open, closed]);
        let whom = Whom {
            address: Some(IpAddr::from([127, 0, 0, 1])),
            name: None,
        };
        let found = Arc::new(Mutex::new(nothing(&job, &whom)));
        run(job, whom, Arc::clone(&found)).await.expect("it runs");
        let found = found.lock().expect("not poisoned").clone();
        let Found::Ports { ports, .. } = &found else {
            panic!("ports");
        };
        let state = |p| ports.iter().find(|q| q.port == p).map(|q| q.state.as_str());
        assert_eq!((state(open), state(closed)), (Some("open"), Some("closed")));
    }
}
