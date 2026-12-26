//! Names of what is on the network: DNS first, and NetBIOS for those that DNS
//! does not know. Developer notes: `v2/docs/dev/connections.md`.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use sentinel_probes::{dns, netbios};
use sentinel_store::{Store, StoreError, connected as store};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Most addresses asked for in one round, a minute.
const AT_MOST: i64 = 100;
/// At the same time.
const TOGETHER: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(2);

/// A name from another device: one line of plain text, or none.
fn clean(name: &str, most: usize) -> Option<String> {
    let name = name.trim().trim_end_matches('.');
    let fine = !name.is_empty()
        && name.len() <= most
        && !name.chars().any(|c| c.is_control() || sentinel_snmp::unseen(c));
    fine.then(|| name.to_owned())
}

/// Both names of an address.
pub(crate) async fn ask(address: IpAddr) -> (Option<String>, Option<String>) {
    let query = dns::DnsQuery {
        name: address.to_string(),
        rtype: match dns::record_type("PTR") {
            Some(t) => t,
            None => return (None, None),
        },
        server: None,
        timeout: TIMEOUT,
    };
    let known = dns::lookup(&query).await.ok();
    let known = known.and_then(|r| r.answers.first().and_then(|n| clean(n, 255)));
    let own = match address {
        IpAddr::V4(a) if known.is_none() => netbios::name(a, TIMEOUT).await,
        _ => None,
    };
    (known, own.and_then(|n| clean(&n, 15)))
}

/// Where the name of an address leads. `None` when DNS does not answer or has
/// no address for it.
async fn addresses_of(name: &str, address: IpAddr) -> Option<Vec<String>> {
    let query = dns::DnsQuery {
        name: name.to_owned(),
        rtype: dns::record_type(if address.is_ipv4() { "A" } else { "AAAA" })?,
        server: None,
        timeout: TIMEOUT,
    };
    let said = dns::lookup(&query).await.ok()?;
    let all = said.answers.iter().filter_map(|a| a.parse::<IpAddr>().ok());
    let all: Vec<String> = all.map(|a| a.to_string()).collect();
    (!all.is_empty()).then_some(all)
}

/// Asks for the names of some addresses that were not asked for a day.
pub async fn round(s: &Store, at: i64) -> Result<(), StoreError> {
    let mut conn = s.pool().acquire().await?;
    let addresses = store::nameless(&mut conn, at, AT_MOST).await?;
    drop(conn);
    let turns = Arc::new(Semaphore::new(TOGETHER));
    let mut tasks = JoinSet::new();
    for a in addresses {
        let Ok(ip) = a.parse::<IpAddr>() else { continue };
        let turns = Arc::clone(&turns);
        tasks.spawn(async move {
            let _turn = turns.acquire().await.ok()?;
            let names = ask(ip).await;
            let there = match &names.0 {
                Some(name) => addresses_of(name, ip).await,
                None => None,
            };
            Some((a, names, there))
        });
    }
    while let Some(done) = tasks.join_next().await {
        let Some((address, (known, own), there)) = done.ok().flatten() else {
            continue;
        };
        let mut conn = s.pool().acquire().await?;
        store::named(
            &mut conn,
            &address,
            known.as_deref(),
            own.as_deref(),
            there.as_deref(),
            at,
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_text() {
        assert_eq!(
            clean("pc-0042.example.org.", 255).as_deref(),
            Some("pc-0042.example.org")
        );
        assert_eq!(clean("a\nb", 255), None);
        assert_eq!(clean("core\u{202e}10-ws", 255), None);
        assert_eq!(clean("  ", 255), None);
        assert_eq!(clean("sixteen-letters!", 15), None);
    }
}
