//! The ports' part of a poll. All ports are read every five minutes; those
//! that matter are read at every poll, with all their counters. A port is
//! known by its name even then: a device can renumber its ports without
//! saying so.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use sentinel_snmp::{Device, Hello, SnmpError};
use sentinel_store::interfaces::{self, Kind, Seen};
use sentinel_store::{Store, StoreError};

use super::iftable::{self, Port, Quick};
use super::ports;
use super::traffic::{COUNTED, Counts, Rates, Read, Track, restarted, utilization};
use super::values::Reading;

/// All ports are read this often. A bit less than five minutes, so that a
/// poll that comes a moment early counts.
const ALL_EVERY: Duration = Duration::from_secs(290);

/// What went wrong with the ports. The device answers all the same.
#[derive(Debug, thiserror::Error)]
pub enum PortError {
    /// The device did not say.
    #[error("{0}")]
    Snmp(#[from] SnmpError),
    /// It could not be kept.
    #[error("{0}")]
    Store(#[from] StoreError),
}

/// A port between polls.
#[derive(Debug, Clone)]
struct Known {
    id: i64,
    seen: Seen,
    named: bool,
}

/// The ports of a device between polls.
#[derive(Debug, Default)]
pub struct Ports {
    /// By their number now.
    now: BTreeMap<u32, Known>,
    /// Counters by the id of the port, so that they follow it.
    tracks: HashMap<i64, Track>,
    /// When all were read.
    all: Option<Instant>,
    /// `sysUpTime` at the last poll, and when that was.
    uptime: Option<(u32, Instant)>,
    /// See [`Ports::pass`].
    ahead: Duration,
}

impl Ports {
    /// Makes time go by, for tests that cannot wait for a minute.
    pub fn pass(&mut self, time: Duration) {
        self.ahead += time;
    }

    /// Reads what is due. `watched`: the ids of ports that a check looks at.
    pub async fn poll(
        &mut self,
        store: &Store,
        host: i64,
        at: i64,
        device: &mut Device,
        hello: &Hello,
        watched: &BTreeSet<i64>,
    ) -> Result<Vec<Reading>, PortError> {
        let started = Instant::now() + self.ahead;
        let again = match (self.uptime, hello.uptime) {
            (Some((before, when)), Some(now)) => restarted(before, now, started - when),
            _ => false,
        };
        self.uptime = hello.uptime.map(|u| (u, started));
        let mut full = again || self.all.is_none_or(|t| started - t >= ALL_EVERY);
        let mut quick = BTreeMap::new();
        if !full {
            quick = iftable::quick(device, &self.often(watched)).await?;
            full = quick.iter().any(|(n, q)| self.moved(*n, q));
        }
        let mut out = Vec::new();
        if full {
            let (now, complete) = iftable::ports(device, hello.object_id.as_ref()).await?;
            self.keep(store, host, at, now, complete).await?;
            // Asked again, as their numbers may be others now.
            let often = self.often(watched);
            quick = iftable::quick(device, &often).await?;
            let few: BTreeSet<u32> = often.iter().map(|(n, _)| *n).collect();
            let (when, counters) = iftable::counters(device).await?;
            for (n, counts) in counters {
                if let Some(k) = self.now.get(&n).filter(|_| !few.contains(&n)).cloned() {
                    let rates = self.rates(&k, when, hello.uptime, counts);
                    readings(&k, &rates, false, &mut out);
                }
            }
            self.all = Some(started);
        }
        for (n, q) in &quick {
            // Read a moment ago as another one: the next poll knows.
            if self.moved(*n, q) {
                self.all = None;
                continue;
            }
            self.refresh(store, *n, q).await?;
            if let Some(k) = self.now.get(n).cloned() {
                let rates = self.rates(&k, q.at, hello.uptime, q.counts);
                readings(&k, &rates, true, &mut out);
            }
        }
        Ok(out)
    }

    /// Ports that are read at every poll, and whether they have a name.
    fn often(&self, watched: &BTreeSet<i64>) -> Vec<(u32, bool)> {
        self.now
            .iter()
            .filter(|(_, k)| k.seen.kind == Kind::Bundle || watched.contains(&k.id))
            .map(|(n, k)| (*n, k.named))
            .collect()
    }

    /// This number belongs to another port now, or to none.
    fn moved(&self, n: u32, q: &Quick) -> bool {
        let known = self.now.get(&n);
        known.is_none_or(|k| {
            let name = q.name.as_deref().unwrap_or_default();
            !name.chars().take(200).eq(k.seen.name.chars())
        })
    }

    async fn keep(
        &mut self,
        store: &Store,
        host: i64,
        at: i64,
        now: BTreeMap<u32, Port>,
        complete: bool,
    ) -> Result<(), StoreError> {
        let mut tx = store.pool().begin().await?;
        let seen = now.values().map(|p| p.seen.clone()).collect();
        let ids = ports::sync(&mut tx, host, seen, complete, at).await?;
        tx.commit().await?;
        self.now = now
            .into_iter()
            .filter_map(|(n, p)| {
                let id = *ids.get(&i64::from(n))?;
                let (seen, named) = (p.seen, p.named);
                Some((n, Known { id, seen, named }))
            })
            .collect();
        if complete {
            let there: BTreeSet<i64> = self.now.values().map(|k| k.id).collect();
            self.tracks.retain(|id, _| there.contains(id));
        }
        Ok(())
    }

    /// Writes down when a port that is read often went up or down.
    async fn refresh(&mut self, store: &Store, n: u32, q: &Quick) -> Result<(), StoreError> {
        let Some(k) = self.now.get_mut(&n) else {
            return Ok(());
        };
        let s = &mut k.seen;
        let speed = q.speed_bps.or(s.speed_bps);
        if (&s.admin_status, &s.oper_status, s.speed_bps) == (&q.admin_status, &q.oper_status, speed) {
            return Ok(());
        }
        s.admin_status.clone_from(&q.admin_status);
        s.oper_status.clone_from(&q.oper_status);
        s.speed_bps = speed;
        let mut conn = store.pool().acquire().await?;
        interfaces::status(&mut conn, k.id, s).await
    }

    fn rates(&mut self, k: &Known, at: Instant, uptime: Option<u32>, counts: Counts) -> Rates {
        self.tracks.entry(k.id).or_default().next(Read {
            at: at + self.ahead,
            uptime,
            // What VLANs and tunnels say of their speed is made up.
            speed: k.seen.speed_bps.filter(|_| k.seen.kind != Kind::Virtual),
            counts,
        })
    }
}

/// The values of a port. Kept as graphs are traffic, errors and discards;
/// for a port that is read often each direction and kind of packet too.
/// VLANs and tunnels are only graphed when they are read often.
fn readings(k: &Known, rates: &Rates, often: bool, out: &mut Vec<Reading>) {
    let graph = often || k.seen.kind != Kind::Virtual;
    let mut add = |metric: &str, unit: &str, value: Option<f64>, graph: bool| {
        if let Some(v) = value {
            let mut r = Reading::gauge(metric, k.id.to_string(), unit, v).named(&k.seen.name);
            r.graph = graph;
            out.push(r);
        }
    };
    for (n, (metric, unit)) in COUNTED.iter().enumerate() {
        add(metric, unit, rates[n], if n < 2 { graph } else { often });
    }
    let sum = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or_default() + b.unwrap_or_default()),
    };
    add("port.errors", "/s", sum(rates[2], rates[3]), graph);
    add("port.discards", "/s", sum(rates[4], rates[5]), graph);
    if k.seen.kind != Kind::Virtual {
        for (n, metric) in ["port.in_used", "port.out_used"].iter().enumerate() {
            let used = rates[n].and_then(|r| utilization(r, k.seen.speed_bps));
            add(metric, "%", used, false);
        }
    }
}
