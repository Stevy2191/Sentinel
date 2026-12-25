//! Fast numbers (phase 4, C6): while somebody looks at a map, the ports on it
//! are read every ten seconds, next to the polls that come once a minute.
//! Nothing of this is stored; graphs and checks go on with what the polls
//! read. Developer notes: `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sentinel_snmp::{Limits, Login, Snmp, SnmpError};
use sentinel_store::{Store, snmp_devices};
use tokio::time::MissedTickBehavior;

use crate::credentials;
use crate::devices::iftable;
use crate::devices::traffic::{Read, Track};
use crate::settings::Settings;

/// How often the ports are read.
const EVERY: Duration = Duration::from_secs(10);
/// One reading takes so long at most, as the polls of the device wait for it.
const AT_MOST: Duration = Duration::from_secs(5);
/// Nobody asked for a port in so long: they left.
const LEFT: Duration = Duration::from_secs(60);
/// A device that does not answer is left alone for so long.
const REST: Duration = Duration::from_secs(60);
/// So many ports of one device at most.
const MOST: usize = 64;
/// Older numbers say nothing about now.
const STALE: i64 = 40;
/// Many devices renew their counters only every few seconds, so a rate is
/// taken over 30 seconds. With one track for each of three readings in turn,
/// there still is a new one every ten.
const TRACKS: usize = 3;

/// A port that somebody looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    /// Its host.
    pub host: i64,
    /// Its id.
    pub port: i64,
    /// Its number on the device.
    pub number: u32,
    /// Its name. Another one under this number is another port.
    pub name: String,
    /// Bits per second.
    pub speed: Option<i64>,
}

/// What goes through a port, per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Numbers {
    /// Bits that come in.
    pub coming: Option<f64>,
    /// And go out.
    pub going: Option<f64>,
    /// Errors, both ways.
    pub errors: Option<f64>,
    /// When this was read (Unix seconds).
    pub at: i64,
}

#[derive(Debug)]
struct Watched {
    wanted: Wanted,
    asked: Instant,
    tracks: [Track; TRACKS],
    /// Whose turn it is.
    turn: usize,
    numbers: Option<Numbers>,
}

type Ports = BTreeMap<i64, Watched>;
/// Where a device is, and the sign-in for it.
type Way = (SocketAddr, Login);

struct Shared {
    store: Store,
    settings: Settings,
    snmp: Snmp,
    /// The ports by host. A host that is in here has a task that reads it.
    hosts: Mutex<HashMap<i64, Ports>>,
    /// See [`Fast::pass`].
    ahead: Mutex<Duration>,
}

/// Reads ports often, as long as somebody looks at them.
#[derive(Clone)]
pub struct Fast(Arc<Shared>);

impl Fast {
    /// Nobody looks yet.
    pub fn new(store: Store, settings: Settings, snmp: Snmp) -> Self {
        Self(Arc::new(Shared {
            store,
            settings,
            snmp,
            hosts: Mutex::default(),
            ahead: Mutex::default(),
        }))
    }

    /// Somebody looks at these ports now.
    pub fn look(&self, ports: Vec<Wanted>) {
        for host in self.0.want(ports, self.0.now()) {
            tokio::spawn(Arc::clone(&self.0).follow(host));
        }
    }

    /// What was read of a port a moment ago.
    pub fn numbers(&self, host: i64, port: i64) -> Option<Numbers> {
        let hosts = self.0.hosts();
        let numbers = hosts.get(&host)?.get(&port)?.numbers?;
        (crate::triggers::now() - numbers.at <= STALE).then_some(numbers)
    }

    /// Makes time go by, for tests that cannot wait.
    pub fn pass(&self, time: Duration) {
        *self.0.ahead.lock().unwrap_or_else(PoisonError::into_inner) += time;
    }

    /// Reads a host now, for tests as well. False when nobody looks at it any
    /// more.
    pub async fn read(&self, host: i64) -> anyhow::Result<bool> {
        let Some(ports) = self.0.due(host, self.0.now()) else {
            return Ok(false);
        };
        self.0.read(host, &ports, &mut None).await?;
        Ok(true)
    }
}

impl Shared {
    fn hosts(&self) -> MutexGuard<'_, HashMap<i64, Ports>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ahead(&self) -> Duration {
        *self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> Instant {
        Instant::now() + self.ahead()
    }

    /// Returns the hosts that nobody looked at before.
    fn want(&self, ports: Vec<Wanted>, now: Instant) -> Vec<i64> {
        let mut hosts = self.hosts();
        let mut new = Vec::new();
        for w in ports {
            let own = hosts.entry(w.host).or_insert_with(|| {
                new.push(w.host);
                Ports::new()
            });
            let full = own.len() >= MOST;
            match own.get_mut(&w.port) {
                Some(known) => {
                    known.asked = now;
                    known.wanted = w;
                }
                None if full => {}
                None => {
                    let watched = Watched {
                        wanted: w.clone(),
                        asked: now,
                        tracks: Default::default(),
                        turn: 0,
                        numbers: None,
                    };
                    own.insert(w.port, watched);
                }
            }
        }
        new
    }

    /// What to read of a host now. `None` when everybody left; the host is
    /// forgotten then.
    fn due(&self, host: i64, now: Instant) -> Option<Vec<Wanted>> {
        let mut hosts = self.hosts();
        let own = hosts.get_mut(&host)?;
        own.retain(|_, w| now.saturating_duration_since(w.asked) < LEFT);
        if own.is_empty() {
            hosts.remove(&host);
            return None;
        }
        Some(own.values().map(|w| w.wanted.clone()).collect())
    }

    /// Reads a host until nobody looks at it any more.
    async fn follow(self: Arc<Self>, host: i64) {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut way = None;
        loop {
            every.tick().await;
            let Some(ports) = self.due(host, self.now()) else {
                return;
            };
            if let Err(e) = self.read(host, &ports, &mut way).await {
                tracing::debug!(error = %e, host_id = host, "the ports on a map were not read");
                way = None;
                tokio::time::sleep(REST).await;
            }
        }
    }

    async fn read(&self, host: i64, ports: &[Wanted], way: &mut Option<Way>) -> anyhow::Result<()> {
        let way = match way {
            Some(w) => w,
            None => way.insert(self.way(host).await?),
        };
        let limits = Limits {
            deadline: AT_MOST,
            ..Limits::default()
        };
        // Anew every time: while there is a `Device`, no poll can read it.
        let device = &mut match self.snmp.device(way.0, &way.1, limits).await {
            // A poll is at it.
            Err(SnmpError::OutOfTime) => return Ok(()),
            other => other?,
        };
        let uptime = device.hello().await?.uptime;
        let numbers: Vec<u32> = ports.iter().map(|p| p.number).collect();
        let got = iftable::traffic(device, &numbers).await?;
        let now = crate::triggers::now();
        let ahead = self.ahead();
        let mut hosts = self.hosts();
        let Some(own) = hosts.get_mut(&host) else {
            return Ok(());
        };
        for w in own.values_mut() {
            let Some(t) = got.get(&w.wanted.number) else {
                continue;
            };
            if !t.names.contains(&w.wanted.name) {
                // The next poll finds out where it is now.
                w.tracks = Default::default();
                w.numbers = None;
                continue;
            }
            let rates = w.tracks[w.turn].next(Read {
                at: t.at + ahead,
                uptime,
                speed: w.wanted.speed,
                counts: t.counts,
            });
            w.turn = (w.turn + 1) % TRACKS;
            let [coming, going, wrong_in, wrong_out, ..] = rates;
            if coming.is_some() || going.is_some() {
                w.numbers = Some(Numbers {
                    coming,
                    going,
                    errors: wrong_in.into_iter().chain(wrong_out).reduce(|a, b| a + b),
                    at: now,
                });
            }
        }
        Ok(())
    }

    /// How a poll reaches the device.
    async fn way(&self, host: i64) -> anyhow::Result<Way> {
        let mut conn = self.store.pool().acquire().await?;
        let known = snmp_devices::get(&mut conn, host)
            .await?
            .and_then(|d| d.credential)
            .ok_or_else(|| anyhow::anyhow!("it has not answered over SNMP yet"))?;
        let trial = credentials::trial(&mut conn, &self.settings, host, Some(known.0), None).await?;
        drop(conn);
        let address = sentinel_probes::resolve(&trial.to, Duration::from_secs(5))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok((SocketAddr::new(address, trial.port), trial.login))
    }
}
