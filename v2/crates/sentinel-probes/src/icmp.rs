//! Ping: packet loss, round-trip time (min, average, max) and jitter.
//!
//! Uses an unprivileged ICMP socket where the system allows it (Linux with
//! `net.ipv4.ping_group_range` covering Sentinel's group, the default on
//! current distributions), and a raw socket otherwise (needs
//! `CAP_NET_RAW`). When neither works the error says how to fix it.

use std::net::IpAddr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use socket2::Type as SockType;
use surge_ping::{Client, Config, ICMP, PingIdentifier, PingSequence, SurgeError};
use tokio::task::JoinSet;

use crate::millis;

/// How to ping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PingOptions {
    /// Echo requests to send (1 to 20).
    pub count: u8,
    /// Gap between requests.
    pub gap: Duration,
    /// How long to wait for each reply.
    pub timeout: Duration,
    /// Payload bytes (0 to 1,472).
    pub size: usize,
}

impl Default for PingOptions {
    fn default() -> Self {
        Self {
            count: 5,
            gap: Duration::from_millis(200),
            timeout: Duration::from_secs(1),
            size: 56,
        }
    }
}

impl PingOptions {
    /// Clamps the values to their ranges.
    pub fn clamped(mut self) -> Self {
        self.count = self.count.clamp(1, 20);
        self.size = self.size.min(1472);
        self.timeout = self
            .timeout
            .clamp(Duration::from_millis(100), Duration::from_secs(10));
        self.gap = self.gap.min(Duration::from_secs(3));
        self
    }

    /// Longest a ping can take with these options.
    pub fn longest(&self) -> Duration {
        self.gap * u32::from(self.count.saturating_sub(1)) + self.timeout
    }
}

/// What a ping found.
#[derive(Debug, Clone, PartialEq)]
pub struct PingReport {
    /// The address pinged.
    pub address: IpAddr,
    /// Requests sent.
    pub sent: u8,
    /// Replies received.
    pub received: u8,
    /// Round trips of the replies, in order sent (ms).
    pub rtts: Vec<f64>,
}

impl PingReport {
    /// Lost requests, percent.
    pub fn loss_pct(&self) -> f64 {
        if self.sent == 0 {
            return 100.0;
        }
        f64::from(self.sent - self.received) * 100.0 / f64::from(self.sent)
    }

    /// Fastest round trip (ms).
    pub fn min(&self) -> Option<f64> {
        self.rtts.iter().copied().reduce(f64::min)
    }

    /// Slowest round trip (ms).
    pub fn max(&self) -> Option<f64> {
        self.rtts.iter().copied().reduce(f64::max)
    }

    /// The round trip in the middle (ms): half are faster, half slower. One
    /// slow answer does not move it.
    pub fn median(&self) -> Option<f64> {
        let mut all = self.rtts.clone();
        all.sort_by(f64::total_cmp);
        let upper = *all.get(all.len() / 2)?;
        Some(if all.len().is_multiple_of(2) {
            f64::midpoint(all[all.len() / 2 - 1], upper)
        } else {
            upper
        })
    }

    /// Average round trip (ms).
    pub fn avg(&self) -> Option<f64> {
        (!self.rtts.is_empty()).then(|| self.rtts.iter().sum::<f64>() / self.rtts.len() as f64)
    }

    /// Jitter: the average difference between consecutive round trips (ms),
    /// as in RFC 3550 without smoothing. Needs two replies.
    pub fn jitter(&self) -> Option<f64> {
        if self.rtts.len() < 2 {
            return None;
        }
        let diffs: Vec<f64> = self.rtts.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        Some(diffs.iter().sum::<f64>() / diffs.len() as f64)
    }
}

/// Pinging could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PingError {
    /// Not allowed to open an ICMP socket.
    #[error(
        "Sentinel may not send pings on this server. Allow unprivileged ping \
         (sysctl net.ipv4.ping_group_range=\"0 2147483647\", and net.ipv6 for IPv6) \
         or give the server CAP_NET_RAW. ({0})"
    )]
    NoPermission(String),
    /// Any other socket error.
    #[error("Could not open an ICMP socket: {0}")]
    Socket(String),
}

/// A pinger. Every ping has a socket of its own.
///
/// An unprivileged socket has one ICMP identifier for as long as it lives, and
/// firewalls and address translation know a ping by its identifier. When the
/// way to a device changes for a while, a firewall can keep the identifier on
/// the wrong way for as long as pings with it go on, which is forever for a
/// check: the device is back and still shows as down. A new socket has a new
/// identifier. Raw sockets do not need that: there Sentinel numbers each packet
/// itself, so one of them is shared.
#[derive(Default)]
pub struct Pinger {
    raw_v4: Mutex<Option<Client>>,
    raw_v6: Mutex<Option<Client>>,
    seq: AtomicU16,
}

impl std::fmt::Debug for Pinger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pinger").finish_non_exhaustive()
    }
}

impl Pinger {
    /// A pinger; a socket opens with each ping.
    pub fn new() -> Self {
        Self::default()
    }

    fn client(&self, v6: bool) -> Result<Client, PingError> {
        let slot = if v6 { &self.raw_v6 } else { &self.raw_v4 };
        let mut slot = slot
            .lock()
            .map_err(|_| PingError::Socket("lock poisoned".to_owned()))?;
        if let Some(c) = slot.as_ref() {
            return Ok(c.clone());
        }
        let config = Config::builder()
            .kind(if v6 { ICMP::V6 } else { ICMP::V4 })
            .build();
        match Client::new(&config) {
            Ok(c) => {
                if c.get_socket().get_type() == SockType::RAW {
                    *slot = Some(c.clone());
                }
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(PingError::NoPermission(
                e.to_string().lines().last().unwrap_or_default().to_owned(),
            )),
            Err(e) => Err(PingError::Socket(e.to_string())),
        }
    }

    /// Pings `address` `count` times, `gap` apart, each waiting up to
    /// `timeout`. Lost replies are counted, never an error.
    pub async fn ping(&self, address: IpAddr, options: PingOptions) -> Result<PingReport, PingError> {
        let o = options.clamped();
        let client = self.client(address.is_ipv6())?;
        let payload = vec![0x53_u8; o.size];
        let mut tasks = JoinSet::new();
        for n in 0..o.count {
            // A sequence number unique across concurrent pings: with an
            // unprivileged socket the kernel sets the identifier, and it can
            // give one out again.
            let seq = self.seq.fetch_add(1, Ordering::Relaxed);
            let ident = PingIdentifier(seq.rotate_left(8) ^ 0x5e17);
            let client = client.clone();
            let payload = payload.clone();
            let delay = o.gap * u32::from(n);
            tasks.spawn(async move {
                tokio::time::sleep(delay).await;
                let mut pinger = client.pinger(address, ident).await;
                pinger.timeout(o.timeout);
                let got = pinger.ping(PingSequence(seq), &payload).await;
                (n, got)
            });
        }
        let mut replies: Vec<(u8, f64)> = Vec::new();
        let mut first_error = None;
        while let Some(done) = tasks.join_next().await {
            match done {
                Ok((n, Ok((_, rtt)))) => replies.push((n, millis(rtt))),
                Ok((_, Err(SurgeError::Timeout { .. }))) | Err(_) => {}
                Ok((_, Err(SurgeError::IOError(e)))) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    first_error.get_or_insert(PingError::NoPermission(e.to_string()));
                }
                Ok((_, Err(e))) => {
                    tracing::debug!(%address, error = %e, "ping failed");
                }
            }
        }
        if replies.is_empty()
            && let Some(e) = first_error
        {
            return Err(e);
        }
        replies.sort_by_key(|(n, _)| *n);
        Ok(PingReport {
            address,
            sent: o.count,
            received: u8::try_from(replies.len()).unwrap_or(u8::MAX),
            rtts: replies.into_iter().map(|(_, rtt)| rtt).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(rtts: &[f64], sent: u8) -> PingReport {
        PingReport {
            address: IpAddr::from([127, 0, 0, 1]),
            sent,
            received: rtts.len() as u8,
            rtts: rtts.to_vec(),
        }
    }

    #[test]
    fn statistics() {
        let r = report(&[1.0, 3.0, 2.0, 6.0], 5);
        assert_eq!(r.loss_pct(), 20.0);
        assert_eq!((r.min(), r.max(), r.avg()), (Some(1.0), Some(6.0), Some(3.0)));
        assert_eq!(r.median(), Some(2.5));
        assert_eq!(report(&[9.0, 1.0, 2.0], 3).median(), Some(2.0));
        // |3-1| + |2-3| + |6-2| = 7 over 3 gaps
        assert!((r.jitter().unwrap_or_default() - 7.0 / 3.0).abs() < 1e-9);
        let lost = report(&[], 5);
        assert_eq!(lost.loss_pct(), 100.0);
        assert_eq!((lost.avg(), lost.jitter()), (None, None));
        assert_eq!(lost.median(), None);
        assert_eq!(report(&[4.0], 1).jitter(), None);
    }

    #[test]
    fn options_are_clamped() {
        let o = PingOptions {
            count: 0,
            gap: Duration::from_secs(5),
            timeout: Duration::ZERO,
            size: 9000,
        }
        .clamped();
        assert_eq!((o.count, o.size), (1, 1472));
        assert_eq!(o.timeout, Duration::from_millis(100));
        assert_eq!(PingOptions::default().longest(), Duration::from_millis(1800));
    }

    /// A firewall can keep an identifier on the wrong way after an outage.
    #[tokio::test]
    async fn no_two_pings_share_an_unprivileged_socket() {
        let pinger = Pinger::new();
        let (Ok(a), Ok(b)) = (pinger.client(false), pinger.client(false)) else {
            return; // Pings are not allowed on this machine.
        };
        let (a, b) = (a.get_socket(), b.get_socket());
        let same = a.get_native_sock() == b.get_native_sock();
        assert_eq!(same, a.get_type() == SockType::RAW);
    }

    /// Pings the loopback address when this machine allows it; otherwise
    /// checks that the error explains the fix.
    #[tokio::test]
    async fn pings_loopback_or_explains_why_not() {
        let pinger = Pinger::new();
        let o = PingOptions {
            count: 3,
            gap: Duration::from_millis(20),
            ..PingOptions::default()
        };
        match pinger.ping(IpAddr::from([127, 0, 0, 1]), o).await {
            Ok(r) => {
                assert_eq!((r.sent, r.received), (3, 3), "{r:?}");
                assert!(r.avg().is_some_and(|ms| ms < 100.0));
                // Concurrent pings of the same address do not mix replies.
                let (a, b) = tokio::join!(
                    pinger.ping(IpAddr::from([127, 0, 0, 1]), o),
                    pinger.ping(IpAddr::from([127, 0, 0, 1]), o)
                );
                assert_eq!(a.map(|r| r.received), Ok(3));
                assert_eq!(b.map(|r| r.received), Ok(3));
            }
            Err(PingError::NoPermission(why)) => {
                let msg = PingError::NoPermission(why).to_string();
                assert!(msg.contains("ping_group_range") && msg.contains("CAP_NET_RAW"));
            }
            Err(e) => panic!("{e}"),
        }
    }
}
