//! The way to an address on the other side of a redundancy group (phase 4,
//! B4): a traceroute every minute says which members it goes over.
//! Developer notes: `v2/docs/dev/redundancy.md`.

use std::net::IpAddr;
use std::time::Duration;

use sentinel_probes::trace::{TraceOptions, TraceReport, trace};
use sentinel_store::redundancy as store;
use sentinel_store::{Store, StoreError};
use tokio::task::JoinSet;

use crate::tools::targets::never;

/// How often a way is traced (seconds).
const AGAIN: i64 = 60;
/// How often to see which are due.
const LOOK: Duration = Duration::from_secs(15);
/// Most ways traced at the same time.
const AT_ONCE: usize = 8;
/// Longest time for one.
const AT_MOST: Duration = Duration::from_secs(20);
const LOOKUP: Duration = Duration::from_secs(5);

/// Whether this can be traced: an address or a DNS name.
///
/// # Errors
/// What is wrong, for the person who typed it.
pub fn may_trace(to: &str) -> Result<(), &'static str> {
    const WRONG: &str = "Enter an address such as 10.30.0.10, or a DNS name.";
    let number = |l: &str| l.bytes().all(|b| b.is_ascii_digit());
    match to.parse::<IpAddr>() {
        Ok(ip) if never(ip) || ip.is_loopback() => Err("Sentinel does not trace the way to this address."),
        Ok(_) => Ok(()),
        Err(_) if to.rsplit('.').next().is_some_and(number) => Err(WRONG),
        Err(_) => match crate::hosts::dns_name(Some(to)) {
            Ok(Some(_)) => Ok(()),
            _ => Err(WRONG),
        },
    }
}

/// The routers on the way. Not the address itself: it is on the other side
/// whichever way leads there.
fn routers(r: &TraceReport, to: IpAddr) -> Vec<String> {
    let hops = r.hops.iter().filter_map(|h| h.address);
    hops.filter(|a| *a != to)
        .map(|a| a.to_canonical().to_string())
        .collect()
}

async fn way(to: &str) -> Result<Vec<String>, String> {
    let ip = sentinel_probes::resolve(to, LOOKUP)
        .await
        .map_err(|e| e.to_string())?;
    if never(ip) || ip.is_loopback() {
        return Err(format!("{to} leads to {ip}, which Sentinel does not trace"));
    }
    match tokio::time::timeout(AT_MOST, trace(ip, TraceOptions::default())).await {
        Ok(Ok(r)) => Ok(routers(&r, ip)),
        Ok(Err(e)) => Err(format!("The way could not be traced: {e}")),
        Err(_) => Err("The traceroute did not finish".to_owned()),
    }
}

/// Keeps what a trace found. `false`: it goes another way than at the last
/// look, so nothing is kept until a second trace was made (`sure`).
pub async fn save_way(
    s: &Store,
    group: i64,
    to: &str,
    found: Result<&[String], &str>,
    sure: bool,
    at: i64,
) -> Result<bool, StoreError> {
    let mut tx = s.pool().begin().await?;
    let on = match found {
        Ok(routers) => {
            let (now, before) = store::on_the_way(&mut tx, group, routers).await?;
            if now != before && !sure {
                return Ok(false);
            }
            Ok(now)
        }
        Err(why) => Err(why),
    };
    store::save_route(&mut tx, group, to, on.as_deref().map_err(|e| *e), at).await?;
    tx.commit().await?;
    Ok(true)
}

async fn one(s: Store, group: i64, to: String) -> Result<(), StoreError> {
    let mut found = way(&to).await;
    let said = found.as_deref().map_err(String::as_str);
    if save_way(&s, group, &to, said, false, crate::health::now()).await? {
        return Ok(());
    }
    // Traffic can go two ways at once, so both traces count together.
    let again = way(&to).await;
    found = found.and_then(|all| Ok([all, again?].concat()));
    let said = found.as_deref().map_err(String::as_str);
    save_way(&s, group, &to, said, true, crate::health::now()).await?;
    Ok(())
}

/// Traces the ways that are due.
async fn round(s: &Store) -> Result<(), StoreError> {
    let mut conn = s.pool().acquire().await?;
    let due = store::to_trace(&mut conn, crate::health::now() - AGAIN).await?;
    drop(conn);
    let mut due = due.into_iter();
    let mut tasks = JoinSet::new();
    for (group, to) in due.by_ref().take(AT_ONCE) {
        tasks.spawn(one(s.clone(), group, to));
    }
    while let Some(done) = tasks.join_next().await {
        match done {
            Ok(Err(e)) => tracing::warn!(error = %e, "keeping a traced way failed"),
            Err(e) => tracing::warn!(error = %e, "tracing a way failed"),
            Ok(Ok(())) => {}
        }
        if let Some((group, to)) = due.next() {
            tasks.spawn(one(s.clone(), group, to));
        }
    }
    Ok(())
}

pub(super) fn spawn(s: Store) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(LOOK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = round(&s).await {
                tracing::warn!(error = %e, "tracing the ways of redundancy groups failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use sentinel_probes::trace::Hop;

    use super::*;

    #[test]
    fn what_can_be_traced() {
        for fine in ["10.30.0.10", "2001:db8::1", "srv-annex.example.org", "files"] {
            assert_eq!(may_trace(fine), Ok(()), "{fine}");
        }
        for wrong in [
            "10.30.0.300",
            "10.30",
            "a b",
            "http://x",
            "127.0.0.1",
            "169.254.169.254",
            "224.0.0.1",
        ] {
            assert!(may_trace(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_address_itself_is_no_router() {
        let ip = |last| IpAddr::from([10, 30, 0, last]);
        let hop = |number, address| Hop {
            number,
            address,
            times_ms: Vec::new(),
        };
        let r = TraceReport {
            hops: vec![hop(1, Some(ip(1))), hop(2, None), hop(3, Some(ip(9)))],
            reached: true,
        };
        assert_eq!(routers(&r, ip(9)), ["10.30.0.1"]);
    }
}
