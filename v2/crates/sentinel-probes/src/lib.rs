//! Sentinel 2 network checks (task D5: ICMP and TCP; HTTP and TLS in D6,
//! DNS and domain expiry in D7). Each check is a plain async function or
//! type that measures and reports; turning a report into a state
//! (thresholds, output text) is the server's job (`sentinel_server::probes`).
//! Developer notes: `v2/docs/dev/probes.md`.

pub mod cert;
pub mod dns;
pub mod domain;
pub mod http;
pub mod icmp;
pub mod names;
pub mod netbios;
pub mod tcp;
pub mod trace;

use std::net::IpAddr;
use std::time::Duration;

/// Looking up a name failed or found nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Could not look up {name}: {reason}")]
pub struct ResolveError {
    /// The name.
    pub name: String,
    /// Why.
    pub reason: String,
}

/// An address for `target` (an IP address or a DNS name, looked up as
/// [`names::lookup`] does). IPv4 is preferred when a name has both.
pub async fn resolve(target: &str, timeout: Duration) -> Result<IpAddr, ResolveError> {
    let target = target.trim().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = target.parse::<IpAddr>() {
        return Ok(ip);
    }
    let fail = |reason: String| ResolveError {
        name: target.to_owned(),
        reason,
    };
    let found = tokio::time::timeout(timeout, names::lookup(target))
        .await
        .map_err(|_| fail("no answer in time".to_owned()))?
        .map_err(|e| fail(e.to_string()))?;
    found
        .iter()
        .find(|ip| ip.is_ipv4())
        .or_else(|| found.first())
        .copied()
        .ok_or_else(|| fail("no addresses".to_owned()))
}

/// Lets this process have as many open files as the system permits. Every
/// check has a socket of its own, and Docker may start a container with a
/// limit of 1,024 that the process itself can raise. Gives the limit there is
/// now.
pub fn room_for_sockets() -> std::io::Result<u64> {
    use nix::sys::resource::{Resource, getrlimit, setrlimit};
    let (soft, hard) = getrlimit(Resource::RLIMIT_NOFILE)?;
    if soft < hard {
        setrlimit(Resource::RLIMIT_NOFILE, hard, hard)?;
    }
    Ok(hard)
}

/// Milliseconds as a float, for measured times.
pub fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_room_for_sockets() {
        use nix::sys::resource::{Resource, getrlimit};
        let most = room_for_sockets().expect("a limit");
        assert_eq!(getrlimit(Resource::RLIMIT_NOFILE).expect("a limit"), (most, most));
    }

    #[tokio::test]
    async fn addresses_pass_through_and_names_resolve() {
        let t = Duration::from_secs(2);
        assert_eq!(
            resolve("10.20.0.1", t).await,
            Ok("10.20.0.1".parse().unwrap_or(IpAddr::from([0, 0, 0, 0])))
        );
        assert_eq!(resolve("[2001:db8::1]", t).await.map(|ip| ip.is_ipv6()), Ok(true));
        assert_eq!(resolve("localhost", t).await.map(|ip| ip.is_loopback()), Ok(true));
        assert!(resolve("no-such-host.invalid", t).await.is_err());
    }
}
