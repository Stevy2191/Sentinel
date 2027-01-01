//! The ports' part of a poll. All ports are read every five minutes; those
//! that matter are read at every poll, with all their counters. A port is
//! known by its name even then: a device can renumber its ports without
//! saying so.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use ipnet::Ipv4Net;
use sentinel_snmp::{Device, Hello, Oid, SnmpError, Value};
use sentinel_store::interfaces::{self, Interface, Kind, Seen};
use sentinel_store::neighbors as heard;
use sentinel_store::{Store, StoreError, address_use, hosts, stations};
use sqlx::PgConnection;

use super::iftable::{self, Port, Quick};
use super::neighbors;
use super::port_check::{DISCARDS, ERRORS, Flaps, PortNow, USED};
use super::port_extras::{Place, Places};
use super::port_hour::{Flow, counts_bytes};
use super::port_kinds::{self, Kinds};
use super::ports;
use super::roles::{self, Around, Behind};
use super::traffic::{COUNTED, Counts, Rates, Read, Track, restarted, utilization};
use super::values::Reading;
use crate::tags;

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

/// What is asked of the ports of a device.
#[derive(Debug, Default)]
pub struct Asked {
    /// The ids of ports that a check looks at.
    pub watched: BTreeSet<i64>,
    /// Its profile says that it is a router or a firewall.
    pub gateway: bool,
}

/// A port between polls.
#[derive(Debug, Clone)]
struct Known {
    id: i64,
    seen: Seen,
    named: bool,
    /// Its role says to read it at every poll.
    matters: bool,
    /// The bundle it is part of.
    bundle: Option<i64>,
    /// The speed it has when nothing is wrong.
    usual: Option<i64>,
}

/// What a poll of the ports came back with.
#[derive(Debug, Default)]
pub struct Polled {
    /// Their values.
    pub readings: Vec<Reading>,
    /// How those are that a check looks at, by id; `None` when this poll
    /// cannot say.
    pub now: HashMap<i64, Option<PortNow>>,
    /// All ports were read, and what they are for is up to date.
    pub all: bool,
}

/// The ports of a device between polls.
#[derive(Debug, Default)]
pub struct Ports {
    /// By their number now.
    now: BTreeMap<u32, Known>,
    /// Counters by the id of the port, so that they follow it.
    tracks: HashMap<i64, Track>,
    /// When they went up and down, by id too.
    flaps: HashMap<i64, Flaps>,
    /// What kinds of errors they have.
    kinds: Kinds,
    /// The device did not tell of all its ports.
    partial: bool,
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

    /// The ports there are now, by their number.
    pub fn places(&self) -> Places {
        let place = |k: &Known| Place {
            id: k.id,
            names: [k.seen.name.clone(), k.seen.long_name.clone()],
            physical: k.seen.kind == Kind::Physical,
            up: k.seen.oper_status == "up",
        };
        self.now.iter().map(|(n, k)| (*n, place(k))).collect()
    }

    /// Reads what is due.
    pub async fn poll(
        &mut self,
        store: &Store,
        host: i64,
        at: i64,
        device: &mut Device,
        hello: &Hello,
        spec: &Asked,
    ) -> Result<Polled, PortError> {
        let watched = &spec.watched;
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
        if again {
            // It was down all together.
            self.flaps.clear();
        }
        let mut out = Polled {
            all: full,
            ..Polled::default()
        };
        if full {
            let (now, complete) = iftable::ports(device, hello.object_id.as_ref()).await?;
            self.keep(store, host, at, now, complete).await?;
            self.partial = !complete;
            // What is around the ports is not worth losing their values for.
            if let Err(e) = self.around(store, host, at, device, hello, spec.gateway).await {
                tracing::debug!(error = %e, host_id = host, "neighbors of a device were not read");
            }
            self.learn(store, host).await?;
            // Asked again, as their numbers may be others now.
            let often = self.often(watched);
            quick = iftable::quick(device, &often).await?;
            let few: BTreeSet<u32> = often.iter().map(|(n, _)| *n).collect();
            let (when, counters) = iftable::counters(device).await?;
            let bad = |n: &u32| {
                let counts = counters.get(n);
                counts.is_some_and(|c| c[2..4].iter().flatten().any(|c| c.value > 0))
            };
            let bad: Vec<port_kinds::Port> = self
                .now
                .iter()
                .filter(|(n, k)| k.seen.kind == Kind::Physical && bad(n))
                .map(|(n, k)| port_kinds::Port {
                    number: *n,
                    id: k.id,
                    name: k.seen.name.clone(),
                })
                .collect();
            let object_id = hello.object_id.as_ref();
            match self
                .kinds
                .read(device, object_id, hello.uptime, self.ahead, &bad)
                .await
            {
                Ok(kinds) => out.readings.extend(kinds),
                // Not worth losing the ports for.
                Err(e) => tracing::debug!(error = %e, host_id = host, "kinds of errors were not read"),
            }
            for (n, counts) in counters {
                if let Some(k) = self.now.get(&n).filter(|_| !few.contains(&n)).cloned() {
                    let rates = self.rates(&k, when, hello.uptime, counts);
                    readings(&k, &rates, false, &mut out.readings);
                }
            }
            self.all = Some(started);
        }
        let bytes = hello.description.as_deref().is_some_and(counts_bytes);
        for (n, q) in &quick {
            // Read a moment ago as another one: the next poll knows.
            if self.moved(*n, q) {
                self.all = None;
                if let Some(k) = self.now.get(n) {
                    out.now.insert(k.id, None);
                }
                continue;
            }
            self.refresh(store, *n, q).await?;
            if let Some(k) = self.now.get(n).cloned() {
                let rates = self.rates(&k, q.at, hello.uptime, q.counts);
                readings(&k, &rates, true, &mut out.readings);
                let changes = self.flaps.entry(k.id).or_default().next(
                    q.at + self.ahead,
                    &q.oper_status,
                    q.last_change,
                    hello.uptime,
                );
                if watched.contains(&k.id) {
                    out.now.insert(k.id, Some(now(&k, &rates, changes, bytes)));
                }
            }
        }
        if self.partial {
            for id in watched {
                out.now.entry(*id).or_insert(None);
            }
        }
        let known = out.now.iter_mut().filter_map(|(id, p)| Some((id, p.as_mut()?)));
        for (id, p) in known.filter(|(_, p)| p.seen.kind == Kind::Bundle) {
            let members = self.now.values().filter(|k| k.bundle == Some(*id));
            let up = members.clone().filter(|k| k.seen.oper_status == "up").count();
            p.members = Some((up, members.count()));
        }
        Ok(out)
    }

    /// Ports that are read at every poll, and whether they have a name.
    fn often(&self, watched: &BTreeSet<i64>) -> Vec<(u32, bool)> {
        self.now
            .iter()
            .filter(|(_, k)| {
                k.matters
                    || k.seen.kind == Kind::Bundle
                    || watched.contains(&k.id)
                    || k.bundle.is_some_and(|b| watched.contains(&b))
            })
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
                // Until its neighbors were read again.
                let matters = self.now.values().any(|k| k.id == id && k.matters);
                Some((
                    n,
                    Known {
                        id,
                        seen,
                        named,
                        matters,
                        bundle: None,
                        usual: None,
                    },
                ))
            })
            .collect();
        if complete {
            let there: BTreeSet<i64> = self.now.values().map(|k| k.id).collect();
            self.tracks.retain(|id, _| there.contains(id));
            self.flaps.retain(|id, _| there.contains(id));
        }
        Ok(())
    }

    /// What is known of the ports by now besides what the device says.
    async fn learn(&mut self, store: &Store, host: i64) -> Result<(), StoreError> {
        let mut conn = store.pool().acquire().await?;
        interfaces::learn_speeds(&mut conn, host).await?;
        let all: HashMap<i64, Interface> = interfaces::list(&mut conn, host)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
        for k in self.now.values_mut() {
            if let Some(p) = all.get(&k.id) {
                k.bundle = p.bundle_id;
                k.usual = p.usual_speed_bps;
            }
        }
        Ok(())
    }

    /// Reads what is on the other end of the ports, and finds out from that
    /// what each is for.
    async fn around(
        &mut self,
        store: &Store,
        host: i64,
        at: i64,
        device: &mut Device,
        hello: &Hello,
        gateway: bool,
    ) -> Result<(), PortError> {
        let list = async || -> Result<BTreeMap<u32, Interface>, StoreError> {
            let mut conn = store.pool().acquire().await?;
            let all = interfaces::list(&mut conn, host).await?.into_iter();
            Ok(all
                .filter(|p| !p.gone)
                .filter_map(|p| Some((u32::try_from(p.seen.if_index).ok()?, p)))
                .collect())
        };
        let mut known = list().await?;
        if first_down(store, device, hello, &known, at).await? {
            known = list().await?;
        }
        let mut said = neighbors::read(device, &known).await?;
        let bundles = roles::bundles(device, &known).await?;
        let mut ways = roles::ways(device).await?;
        if gateway && ways.forwards {
            ways.lines = roles::lines(device).await?;
        }
        let out: Vec<i64> = ways
            .out
            .iter()
            .filter_map(|n| known.get(n).map(|p| p.id))
            .collect();

        let own: Vec<(i64, Ipv4Net)> = ways
            .own
            .iter()
            .filter_map(|(n, a)| Some((known.get(n).filter(|p| !made_up(&p.seen.name))?.id, *a)))
            .collect();

        let mut tx = store.pool().begin().await.map_err(StoreError::from)?;
        interfaces::set_default_route(&mut tx, host, &out).await?;
        address_use::sync_own(&mut tx, host, &own, at).await?;
        heard::itself(&mut tx, host, hello.name.as_deref(), said.chassis.as_deref()).await?;
        if !said.heard.is_empty() {
            let [chassis, macs, addresses, names] = neighbors::clues(&said.heard);
            let ours = heard::candidates(&mut tx, host, &chassis, &macs, &addresses, &names, at).await?;
            let mut theirs: BTreeMap<i64, Vec<Interface>> = BTreeMap::new();
            for h in &mut said.heard {
                let Some(peer) = neighbors::host_of(h, &ours) else {
                    continue;
                };
                h.peer_id = Some(peer);
                if let std::collections::btree_map::Entry::Vacant(e) = theirs.entry(peer) {
                    e.insert(interfaces::list(&mut tx, peer).await?);
                }
                h.peer_port_id = theirs.get(&peer).and_then(|t| neighbors::port_of(h, t));
                if neighbors::unclear(&h.kind)
                    && let Some((role, kind)) = tags::role_of(&mut tx, peer).await.map_err(tags::as_store)?
                    && let Some(known) = neighbors::known_as(&h.kind, role.as_deref(), &kind)
                {
                    known.clone_into(&mut h.kind);
                }
            }
        }
        heard::sync(&mut tx, host, &said.heard, said.complete, at).await?;
        // Others may have heard this one before its ports were known.
        neighbors::recognize(&mut tx, host).await?;
        // Half of the neighbors would make uplinks look like other ports.
        let mut roles: BTreeMap<i64, String> = known.values().map(|p| (p.id, p.role.clone())).collect();
        if said.complete {
            let around = Around {
                behind: behind(&mut tx, host).await?,
                ports: known,
                bundles,
                heard: &said.heard,
                ways,
                gateway,
            };
            let changes = roles::decide(&around, at);
            interfaces::place(&mut tx, &changes).await?;
            let chosen: BTreeSet<i64> = around
                .ports
                .values()
                .filter(|p| p.role_set)
                .map(|p| p.id)
                .collect();
            for c in changes.iter().filter(|c| !chosen.contains(&c.id)) {
                roles.insert(c.id, c.role.to_owned());
            }
        }
        tx.commit().await.map_err(StoreError::from)?;
        for k in self.now.values_mut() {
            k.matters = roles.get(&k.id).is_some_and(|r| roles::matters(r));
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

/// What is behind each port by the MAC table that was read last.
async fn behind(conn: &mut PgConnection, host: i64) -> Result<BTreeMap<i64, Behind>, StoreError> {
    let mut kinds: HashMap<i64, Option<(&'static str, String)>> = HashMap::new();
    let mut out = BTreeMap::new();
    for b in stations::behind(conn, host).await? {
        let mut this = Behind {
            stations: b.stations,
            ..Behind::default()
        };
        for id in b.hosts {
            if let std::collections::hash_map::Entry::Vacant(e) = kinds.entry(id) {
                let known = tags::role_of(conn, id).await.map_err(tags::as_store)?;
                let kind =
                    known.and_then(|(role, kind)| neighbors::known_as("other", role.as_deref(), &kind));
                e.insert(match kind {
                    Some(kind) => hosts::get(conn, id, false).await?.map(|h| (kind, h.name)),
                    None => None,
                });
            }
            match kinds.get(&id).and_then(Option::as_ref) {
                Some(("switch" | "router", name)) => {
                    this.switch.get_or_insert_with(|| name.clone());
                }
                Some(("server" | "access_point", _)) => this.host = true,
                _ => {}
            }
        }
        out.insert(b.port_id, this);
    }
    Ok(out)
}

/// A bridge that a server has for its own containers and virtual machines: its
/// subnet is only inside of that server.
fn made_up(port: &str) -> bool {
    let of = |start: &str| port.strip_prefix(start);
    ["docker", "virbr", "lxcbr", "lxdbr", "podman", "veth", "cni"]
        .iter()
        .any(|s| of(s).is_some())
        || of("br-").is_some_and(|id| id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Asks since when ports are down that were just seen for the first time
/// (`ifLastChange`), so that ports without a cable are known as such at once.
async fn first_down(
    store: &Store,
    device: &mut Device,
    hello: &Hello,
    ports: &BTreeMap<u32, Interface>,
    at: i64,
) -> Result<bool, PortError> {
    const LAST_CHANGE: [u32; 10] = [1, 3, 6, 1, 2, 1, 2, 2, 1, 9];
    let Some(up) = hello.uptime else {
        return Ok(false);
    };
    let of = |n: u32| Oid::from_slice(&LAST_CHANGE).child(n);
    let new: Vec<(u32, i64)> = ports
        .iter()
        .filter(|(_, p)| p.down_since == Some(at))
        .map(|(n, p)| (*n, p.id))
        .collect();
    if new.is_empty() {
        return Ok(false);
    }
    let ask: Vec<Oid> = new.iter().map(|(n, _)| of(*n)).collect();
    let said = device.get(&ask).await?;
    let since: Vec<(i64, i64)> = new
        .iter()
        .filter_map(|(n, id)| {
            let when = said.get(&of(*n)).and_then(Value::int)?;
            // Later than now: the uptime went around since.
            let ago = i64::from(up).checked_sub(when).filter(|a| *a >= 0)? / 100;
            Some((*id, at - ago))
        })
        .collect();
    let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
    interfaces::were_down(&mut conn, &since, at).await?;
    Ok(true)
}

/// How a port is that a check looks at.
fn now(k: &Known, rates: &Rates, changes: usize, counts_bytes: bool) -> PortNow {
    let used = |n: usize| rates[n].and_then(|r| utilization(r, k.seen.speed_bps));
    let used = if k.seen.kind == Kind::Virtual {
        None
    } else {
        most(used(0), used(1))
    };
    let values = [
        (USED, used),
        (ERRORS, sum(rates[2], rates[3])),
        (DISCARDS, sum(rates[4], rates[5])),
    ];
    PortNow {
        seen: k.seen.clone(),
        values: values.into_iter().filter_map(|(m, v)| Some((m, v?))).collect(),
        changes,
        usual_bps: k.usual,
        members: None,
        trouble: Vec::new(),
        flow: Flow::of(
            rates,
            k.seen.speed_bps.filter(|_| k.seen.kind != Kind::Virtual),
            counts_bytes,
        ),
        counts_bytes,
    }
}

fn most(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn sum(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or_default() + b.unwrap_or_default()),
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
    add("port.errors", "/s", sum(rates[2], rates[3]), graph);
    add("port.discards", "/s", sum(rates[4], rates[5]), graph);
    if k.seen.kind != Kind::Virtual {
        for (n, metric) in ["port.in_used", "port.out_used"].iter().enumerate() {
            let used = rates[n].and_then(|r| utilization(r, k.seen.speed_bps));
            add(metric, "%", used, false);
        }
    }
}
