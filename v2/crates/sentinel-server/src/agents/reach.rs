//! Whether Sentinel can ping a new host (phase 5, B6). If so it does, because
//! a ping tells a host that is down from an agent that does not run. If not,
//! the host is up while its agent reports, and gets the address that the agent
//! says it has.

use std::net::IpAddr;

use sentinel_probes::icmp::{PingOptions, Pinger};
use sentinel_store::audit::{Actor, Origin};

use sentinel_store::{Store, agents as store};

use super::AgentError;
use crate::access::Scope;
use crate::hosts::{CheckMode, HostInput, HostView, Hosts};

/// Tries in the background; a host that somebody changed meanwhile stays as
/// it is. `said` is the agent's own address.
pub fn try_ping(store: &Store, host: i64, said: Option<IpAddr>) {
    let store = store.clone();
    tokio::spawn(async move {
        if let Err(e) = pinged(&store, host, said).await {
            tracing::warn!(host, error = %e, "finding out whether a new host answers to ping failed");
        }
    });
}

async fn pinged(store: &Store, host: i64, said: Option<IpAddr>) -> Result<(), AgentError> {
    if !is_empty(&Hosts::new(store.clone()).get(&Scope::All, host).await?) {
        return Ok(());
    }
    let mut conn = store.pool().acquire().await?;
    let Some(address) = store::reach(&mut conn, host).await? else {
        return match said {
            Some(said) => use_address(store, host, said).await,
            None => Ok(()),
        };
    };
    drop(conn);
    match Pinger::new().ping(address, PingOptions::default()).await {
        Ok(found) if found.received > 0 => use_ping(store, host, address).await,
        Ok(_) => use_address(store, host, address).await,
        Err(e) => {
            tracing::debug!(host, error = %e, "no ping to a new host");
            use_address(store, host, address).await
        }
    }
}

/// Nobody said where it is, or how to look whether it is up.
fn is_empty(host: &HostView) -> bool {
    host.check_mode == CheckMode::Agent && host.address.is_none() && host.dns_name.is_none()
}

/// The host is checked with ping from now on.
pub async fn use_ping(store: &Store, host: i64, address: IpAddr) -> Result<(), AgentError> {
    fill(store, host, address, CheckMode::Icmp).await
}

/// The host gets the address that its agent says, and is not pinged: at another
/// site the same private address may be another device here, which would answer.
pub async fn use_address(store: &Store, host: i64, address: IpAddr) -> Result<(), AgentError> {
    if !leads_somewhere(address) {
        return Ok(());
    }
    fill(store, host, address, CheckMode::Agent).await
}

/// The agent said whether the host is up, and it is gone. Ping does from now
/// on, if the host answers; else nothing does, or it would be down at once.
pub(super) async fn without_agent(
    store: &Store,
    host: i64,
    (actor, origin): (&Actor, &Origin),
) -> Result<(), AgentError> {
    let hosts = Hosts::new(store.clone());
    let now = hosts.get(&Scope::All, host).await?;
    if now.check_mode != CheckMode::Agent {
        return Ok(());
    }
    let address: Option<IpAddr> = match (&now.address, &now.dns_name) {
        (Some(address), _) => address.parse().ok(),
        (None, Some(name)) => match tokio::net::lookup_host((name.as_str(), 0)).await {
            Ok(mut found) => found.next().map(|a| a.ip()),
            Err(_) => None,
        },
        (None, None) => None,
    };
    let answers = match address {
        Some(address) => Pinger::new()
            .ping(address, PingOptions::default())
            .await
            .is_ok_and(|found| found.received > 0),
        None => false,
    };
    let input = HostInput {
        name: now.name,
        kind: Some(now.kind),
        dns_name: now.dns_name,
        address: now.address,
        addresses: now.addresses,
        check_mode: if answers { CheckMode::Icmp } else { CheckMode::None },
        check_port: None,
        check_target: None,
        notes: now.notes,
        links: now.links,
    };
    hosts.update(&Scope::All, host, &input, actor, origin).await?;
    Ok(())
}

/// Not an address that every machine has, or none.
pub(super) fn leads_somewhere(address: IpAddr) -> bool {
    let link_local = match address {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    };
    !(address.is_loopback() || address.is_unspecified() || address.is_multicast() || link_local)
}

async fn fill(store: &Store, host: i64, address: IpAddr, check_mode: CheckMode) -> Result<(), AgentError> {
    let hosts = Hosts::new(store.clone());
    let now = hosts.get(&Scope::All, host).await?;
    if !is_empty(&now) {
        return Ok(());
    }
    let input = HostInput {
        name: now.name,
        kind: Some(now.kind),
        dns_name: None,
        address: Some(address.to_string()),
        addresses: now.addresses,
        check_mode,
        check_port: None,
        check_target: None,
        notes: now.notes,
        links: now.links,
    };
    let (actor, origin) = (Actor::system("agents"), Origin::default());
    hosts.update(&Scope::All, host, &input, &actor, &origin).await?;
    Ok(())
}
