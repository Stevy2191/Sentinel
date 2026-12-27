//! Whether Sentinel can ping a new host (phase 5, B6). If so it does, because
//! a ping tells a host that is down from an agent that does not run. If not,
//! the host is up while its agent reports.

use std::net::IpAddr;

use sentinel_probes::icmp::{PingOptions, Pinger};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::{Store, agents as store};

use super::AgentError;
use crate::access::Scope;
use crate::hosts::{CheckMode, HostInput, Hosts};

/// Tries in the background; a host that somebody changed meanwhile stays as
/// it is.
pub fn try_ping(store: &Store, host: i64) {
    let store = store.clone();
    tokio::spawn(async move {
        if let Err(e) = pinged(&store, host).await {
            tracing::warn!(host, error = %e, "finding out whether a new host answers to ping failed");
        }
    });
}

async fn pinged(store: &Store, host: i64) -> Result<(), AgentError> {
    let mut conn = store.pool().acquire().await?;
    let Some(address) = store::reach(&mut conn, host).await? else {
        return Ok(());
    };
    drop(conn);
    match Pinger::new().ping(address, PingOptions::default()).await {
        Ok(found) if found.received > 0 => use_ping(store, host, address).await,
        Ok(_) => Ok(()),
        Err(e) => {
            tracing::debug!(host, error = %e, "no ping to a new host");
            Ok(())
        }
    }
}

/// The host is checked with ping from now on.
pub async fn use_ping(store: &Store, host: i64, address: IpAddr) -> Result<(), AgentError> {
    let hosts = Hosts::new(store.clone());
    let now = hosts.get(&Scope::All, host).await?;
    if now.check_mode != CheckMode::Agent || now.address.is_some() || now.dns_name.is_some() {
        return Ok(());
    }
    let input = HostInput {
        name: now.name,
        kind: Some(now.kind),
        dns_name: None,
        address: Some(address.to_string()),
        addresses: now.addresses,
        check_mode: CheckMode::Icmp,
        check_port: None,
        check_target: None,
        notes: now.notes,
        links: now.links,
    };
    let (actor, origin) = (Actor::system("agents"), Origin::default());
    hosts.update(&Scope::All, host, &input, &actor, &origin).await?;
    Ok(())
}
