//! The per-address sign-in limit: after [`FAILURES`] failed sign-ins from
//! one address within [`WINDOW`], more are refused before any password is
//! hashed. The account lockout stops guessing one account's password; this
//! stops one address from trying many accounts, and from filling the
//! hashing lanes. Developer notes: `v2/docs/dev/accounts.md`.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Failed sign-ins one address may make within [`WINDOW`]. Well above one
/// person's typing mistakes (their account locks at 10), so an office
/// behind one address is not shut out by them.
pub const FAILURES: usize = 30;
/// How far back failures count.
pub const WINDOW: Duration = Duration::from_secs(10 * 60);
/// Addresses remembered at most; the one quiet the longest goes first.
const MAX_ADDRESSES: usize = 10_000;

/// Too many failures from this address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blocked {
    /// Seconds until the next try is allowed (at least 1).
    pub retry_after: u64,
    /// The first refusal since the address was last let through: write it
    /// to the audit log once, not for every request of a flood.
    pub first: bool,
}

#[derive(Debug, Default)]
struct Address {
    /// When each counted attempt began, oldest first; at most [`FAILURES`].
    attempts: VecDeque<Instant>,
    told: bool,
}

/// Counts failed sign-ins per address, in memory (a restart clears it).
/// Cheap to clone; clones share the counts.
#[derive(Debug, Clone, Default)]
pub struct AddressLimit(Arc<Mutex<HashMap<IpAddr, Address>>>);

/// A sign-in under way. It counts as a failure unless
/// [`Attempt::forgive`]n, so tries sent all at once, or dropped halfway,
/// cannot slip past the limit.
#[derive(Debug)]
#[must_use]
pub struct Attempt {
    limit: AddressLimit,
    at: Option<(IpAddr, Instant)>,
}

impl Attempt {
    /// The sign-in worked, or failed for a reason that is not the
    /// client's: do not count it. Earlier failures still count, so signing
    /// in to one's own account does not clear guesses at others.
    pub fn forgive(self) {
        let Some((key, at)) = self.at else { return };
        let mut map = self.limit.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(a) = map.get_mut(&key)
            && let Some(i) = a.attempts.iter().position(|t| *t == at)
        {
            a.attempts.remove(i);
            if a.attempts.is_empty() {
                map.remove(&key);
            }
        }
    }
}

/// What counts as one address: an IPv4 address, or an IPv6 /64 (one
/// customer or network has at least that many).
fn key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(
            || {
                let s = v6.segments();
                Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0).into()
            },
            IpAddr::V4,
        ),
    }
}

impl AddressLimit {
    /// Starts a sign-in from `ip`, or refuses it. Without an address
    /// (never the case for a served request) nothing is limited.
    pub fn begin(&self, ip: Option<IpAddr>) -> Result<Attempt, Blocked> {
        self.begin_at(ip, Instant::now())
    }

    fn begin_at(&self, ip: Option<IpAddr>, now: Instant) -> Result<Attempt, Blocked> {
        let Some(ip) = ip.map(key) else {
            return Ok(Attempt {
                limit: self.clone(),
                at: None,
            });
        };
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !map.contains_key(&ip) && map.len() >= MAX_ADDRESSES {
            map.retain(|_, a| {
                a.attempts
                    .back()
                    .is_some_and(|t| now.saturating_duration_since(*t) < WINDOW)
            });
            if map.len() >= MAX_ADDRESSES
                && let Some(quietest) = map.iter().min_by_key(|(_, a)| a.attempts.back()).map(|(k, _)| *k)
            {
                map.remove(&quietest);
            }
        }
        let a = map.entry(ip).or_default();
        while a
            .attempts
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= WINDOW)
        {
            a.attempts.pop_front();
        }
        if a.attempts.len() >= FAILURES {
            let wait = a.attempts.front().map_or(WINDOW, |t| {
                WINDOW.saturating_sub(now.saturating_duration_since(*t))
            });
            return Err(Blocked {
                retry_after: wait.as_secs() + 1,
                first: !std::mem::replace(&mut a.told, true),
            });
        }
        a.told = false;
        a.attempts.push_back(now);
        Ok(Attempt {
            limit: self.clone(),
            at: Some((ip, now)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Option<IpAddr> {
        s.parse().ok()
    }

    #[test]
    fn failures_block_until_the_oldest_leaves_the_window() {
        let limit = AddressLimit::default();
        let start = Instant::now();
        for i in 0..FAILURES {
            let at = start + Duration::from_secs(i as u64);
            assert!(limit.begin_at(ip("203.0.113.5"), at).is_ok());
        }
        let now = start + Duration::from_secs(60);
        let first = limit.begin_at(ip("203.0.113.5"), now).err();
        assert_eq!(
            first,
            Some(Blocked {
                retry_after: 541,
                first: true
            })
        );
        let again = limit.begin_at(ip("203.0.113.5"), now).err();
        assert_eq!(again.map(|b| b.first), Some(false));
        // Others are not affected.
        assert!(limit.begin_at(ip("203.0.113.6"), now).is_ok());
        // One more try as each failure leaves the window.
        assert!(limit.begin_at(ip("203.0.113.5"), start + WINDOW).is_ok());
        let after = limit.begin_at(ip("203.0.113.5"), start + WINDOW).err();
        assert_eq!(after.map(|b| b.first), Some(true));
    }

    #[test]
    fn a_sign_in_that_works_does_not_count_nor_clear_failures() {
        let limit = AddressLimit::default();
        let now = Instant::now();
        for _ in 0..FAILURES * 2 {
            limit
                .begin_at(ip("203.0.113.5"), now)
                .expect("not limited")
                .forgive();
        }
        assert!(limit.0.lock().expect("lock").is_empty());
        for _ in 0..FAILURES - 1 {
            assert!(limit.begin_at(ip("203.0.113.5"), now).is_ok());
        }
        limit
            .begin_at(ip("203.0.113.5"), now)
            .expect("the last one")
            .forgive();
        assert!(limit.begin_at(ip("203.0.113.5"), now).is_ok());
        assert!(limit.begin_at(ip("203.0.113.5"), now).is_err());
    }

    #[test]
    fn an_ipv6_network_counts_as_one_address() {
        let limit = AddressLimit::default();
        let now = Instant::now();
        for i in 0..FAILURES {
            assert!(limit.begin_at(ip(&format!("2001:db8:1:2::{i:x}")), now).is_ok());
        }
        assert!(limit.begin_at(ip("2001:db8:1:2:ffff::1"), now).is_err());
        assert!(limit.begin_at(ip("2001:db8:1:3::1"), now).is_ok());
        assert_eq!(
            key("::ffff:10.20.0.5".parse().expect("ip")),
            "10.20.0.5".parse::<IpAddr>().expect("ip")
        );
    }

    #[test]
    fn memory_is_bounded() {
        let limit = AddressLimit::default();
        let start = Instant::now();
        for i in 0..MAX_ADDRESSES as u32 + 50 {
            let a = IpAddr::V4(std::net::Ipv4Addr::from(0x0a00_0000 + i));
            assert!(
                limit
                    .begin_at(Some(a), start + Duration::from_millis(i.into()))
                    .is_ok()
            );
        }
        assert_eq!(limit.0.lock().expect("lock").len(), MAX_ADDRESSES);
    }
}
