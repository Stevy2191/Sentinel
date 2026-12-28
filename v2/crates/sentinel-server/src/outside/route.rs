//! The way to each outside service, step by step, every ten minutes
//! (phase 4, F10).

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sentinel_store::outside_routes::{self as store, Due, NewRoute};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::task::JoinSet;
use utoipa::ToSchema;

use crate::tools::found::{Found, PathStep};
use crate::tools::job::{Job, With};
use crate::tools::run::{self, Whom};
use crate::triggers::now;

/// From one try to the next (seconds).
pub const EVERY: i64 = 600;
/// Rounds of packets in a try, and the time between them.
const ROUNDS: u16 = 10;
const GAP: Duration = Duration::from_secs(1);
/// A try that takes longer is given up.
const LONGEST: Duration = Duration::from_secs(120);
/// Services that are followed at the same time.
const AT_ONCE: usize = 4;
/// A router that was not seen at its step for so long is a new one (seconds).
/// Many ways have two or three routers that take turns; those are no change.
const REMEMBERED: i64 = 86_400;

/// A step on the way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RouteStep {
    /// 1 for the first router.
    pub number: u8,
    /// Who answered, the latest first; empty when nobody did.
    pub addresses: Vec<String>,
    /// DNS name of the first one.
    pub name: Option<String>,
    /// Packets without an answer (%).
    pub lost: f64,
    /// Fastest answer (ms).
    pub best: Option<f64>,
    /// Typical answer (ms): half are faster.
    pub typical: Option<f64>,
    /// Slowest answer (ms).
    pub worst: Option<f64>,
}

fn short(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}

fn step(s: &PathStep, names: &BTreeMap<String, String>) -> RouteStep {
    let mut back: Vec<f64> = s.times_ms.iter().flatten().copied().collect();
    back.sort_by(f64::total_cmp);
    #[allow(clippy::cast_precision_loss)]
    let lost = match s.times_ms.len() {
        0 => 100.0,
        n => 100.0 * (n - back.len()) as f64 / n as f64,
    };
    RouteStep {
        number: s.number,
        name: s.addresses.first().and_then(|a| names.get(a)).cloned(),
        addresses: s.addresses.clone(),
        lost: short(lost),
        best: back.first().copied().map(short),
        typical: back.get(back.len() / 2).copied().map(short),
        worst: back.last().copied().map(short),
    }
}

/// Follows the way to an address once.
///
/// # Errors
/// Why nothing was found, in words for people.
pub async fn follow(address: IpAddr) -> Result<(bool, Vec<RouteStep>), String> {
    let job = Job::Path {
        with: With::Icmp,
        rounds: Some(ROUNDS),
        every: GAP,
    };
    let whom = Whom {
        address: Some(address),
        name: None,
    };
    let found = Arc::new(Mutex::new(run::nothing(&job, &whom)));
    tokio::time::timeout(LONGEST, run::run(job, whom, Arc::clone(&found)))
        .await
        .map_err(|_| "Following the route took too long.".to_owned())??;
    let found = found.lock().unwrap_or_else(PoisonError::into_inner);
    let Found::Path {
        reached,
        steps,
        names,
        ..
    } = &*found
    else {
        return Err("Nothing was found.".to_owned());
    };
    let mut steps: Vec<RouteStep> = steps.iter().map(|s| step(s, names)).collect();
    // Without an end, the steps after the last answer say nothing.
    while !reached && steps.last().is_some_and(|s| s.addresses.is_empty()) {
        steps.pop();
    }
    if steps.is_empty() {
        return Err("Nothing on the way answered. A firewall may drop these packets.".to_owned());
    }
    Ok((*reached, steps))
}

async fn one(store: &Store, due: &Due) -> Result<(), StoreError> {
    let at = now();
    let found = match sentinel_probes::resolve(&due.target, Duration::from_secs(5)).await {
        Ok(address) => follow(address)
            .await
            .map(|(reached, steps)| (address, reached, steps)),
        Err(e) => Err(format!("{e}.")),
    };
    let mut conn = store.pool().acquire().await?;
    match found {
        Ok((address, reached, steps)) => {
            let route = NewRoute {
                host_id: due.host_id,
                at,
                address,
                reached,
                steps: &json!(steps),
            };
            store::add(&mut conn, &route).await?;
            store::tried(&mut conn, due.host_id, at, "").await
        }
        Err(why) => store::tried(&mut conn, due.host_id, at, &why).await,
    }
}

/// Follows every way that is due.
pub async fn follow_all(store: &Store) -> Result<(), StoreError> {
    let mut conn = store.pool().acquire().await?;
    let mut due = store::due(&mut conn, now() - EVERY).await?.into_iter();
    drop(conn);
    let mut tasks = JoinSet::new();
    loop {
        while tasks.len() < AT_ONCE {
            let Some(next) = due.next() else { break };
            let store = store.clone();
            tasks.spawn(async move { one(&store, &next).await });
        }
        match tasks.join_next().await {
            None => return Ok(()),
            Some(Ok(done)) => done?,
            Some(Err(e)) => tracing::warn!(error = %e, "following a route failed"),
        }
    }
}

/// Follows the ways from now on.
pub fn spawn(store: Store) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = follow_all(&store).await {
                tracing::warn!(error = %e, "following the routes to outside services failed");
            }
        }
    });
}

/// Loss that goes on to the end is real: a router that answers only some
/// packets meant for itself passes on the others. Half as much later still
/// counts, because few packets vary by chance. Without an end nobody can tell.
pub fn real_loss(steps: &[RouteStep], i: usize, reached: bool) -> bool {
    let Some((here, later)) = steps.get(i..).and_then(<[RouteStep]>::split_first) else {
        return false;
    };
    reached && here.lost > 0.0 && later.iter().all(|s| s.lost >= here.lost / 2.0)
}

/// A step that a new router took over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RouteChange {
    /// When it was seen first (Unix seconds).
    pub at: i64,
    /// The route it was seen in.
    pub route: i64,
    /// The step.
    pub step: u8,
    /// Who was there before.
    pub before: String,
    /// Its DNS name.
    pub before_name: Option<String>,
    /// Who is there now.
    pub now: String,
    /// Its DNS name.
    pub now_name: Option<String>,
}

/// Where the way changed. `routes`: id, time and steps, the oldest first; the
/// first ones only teach what is usual.
pub fn changes(routes: &[(i64, i64, Vec<RouteStep>)]) -> Vec<RouteChange> {
    let mut seen: HashMap<(u8, &str), i64> = HashMap::new();
    let mut last: HashMap<u8, (&str, Option<&String>)> = HashMap::new();
    let mut out = Vec::new();
    for (id, at, steps) in routes {
        for s in steps {
            let Some(now) = s.addresses.first() else { continue };
            let usual = s.addresses.iter().any(|a| {
                seen.get(&(s.number, a.as_str()))
                    .is_some_and(|t| at - t <= REMEMBERED)
            });
            if let Some((before, before_name)) = last.get(&s.number)
                && !usual
                && *before != now.as_str()
            {
                out.push(RouteChange {
                    at: *at,
                    route: *id,
                    step: s.number,
                    before: (*before).to_owned(),
                    before_name: before_name.cloned(),
                    now: now.clone(),
                    now_name: s.name.clone(),
                });
            }
            for a in &s.addresses {
                seen.insert((s.number, a), *at);
            }
            last.insert(s.number, (now, s.name.as_ref()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(number: u8, addresses: &[&str], lost: f64) -> RouteStep {
        RouteStep {
            number,
            addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
            name: None,
            lost,
            best: None,
            typical: None,
            worst: None,
        }
    }

    #[test]
    fn the_numbers_of_a_step() {
        let names = BTreeMap::from([("192.0.2.1".to_owned(), "gw.example.org".to_owned())]);
        let s = step(
            &PathStep {
                number: 3,
                addresses: vec!["192.0.2.1".to_owned(), "192.0.2.2".to_owned()],
                times_ms: vec![Some(4.0), None, Some(2.004), Some(9.0)],
            },
            &names,
        );
        assert_eq!(s.name.as_deref(), Some("gw.example.org"));
        assert_eq!(
            (s.lost, s.best, s.typical, s.worst),
            (25.0, Some(2.0), Some(4.0), Some(9.0))
        );
    }

    #[test]
    fn loss_counts_when_it_goes_on() {
        let steps = [
            at(1, &["a"], 0.0),
            at(2, &["b"], 60.0),
            at(3, &["c"], 20.0),
            at(4, &["d"], 10.0),
        ];
        let real: Vec<bool> = (0..4).map(|i| real_loss(&steps, i, true)).collect();
        assert_eq!(real, [false, false, true, true]);
        assert!(!real_loss(&steps, 3, false));
        assert!(!real_loss(&steps, 9, true));
    }

    #[test]
    fn a_new_router_is_a_change_but_taking_turns_is_not() {
        let hour = 3600;
        let run = |n: i64, two: &[&str]| (n, n * hour, vec![at(1, &["a"], 0.0), at(2, two, 0.0)]);
        let got = changes(&[
            run(1, &["b"]),
            run(2, &["c"]),
            run(3, &["b"]),
            run(4, &["c"]),
            run(5, &[]),
            run(6, &["d", "b"]),
            run(7, &["x"]),
            run(8, &["x"]),
            run(40, &["b"]),
        ]);
        let got: Vec<_> = got
            .iter()
            .map(|c| (c.route, c.step, c.before.as_str(), c.now.as_str()))
            .collect();
        assert_eq!(got, [(2, 2, "b", "c"), (7, 2, "d", "x"), (40, 2, "x", "b")]);
    }
}
