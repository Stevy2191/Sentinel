//! Ports on which a program of this server waits for others. What the system
//! says is in `sock_diag.rs` and `windows.rs`; nothing there needs an
//! administrator.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::IpAddr;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog;

use super::{Word, top};

#[cfg(target_os = "linux")]
mod sock_diag;
#[cfg(target_os = "linux")]
pub use sock_diag::Source;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Source;

const EVERY: Duration = Duration::from_secs(25);
/// More than this many is nothing for a person.
const MOST: usize = 200;
/// The usual port of WireGuard, which is among those of the moment.
const WIREGUARD: u16 = 51820;

/// One socket that waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    udp: bool,
    address: IpAddr,
    port: u16,
    /// What listens there, if the system says.
    program: Option<String>,
}

/// What was found the last time.
#[derive(Debug, Default)]
pub struct Ports {
    asked: Option<Instant>,
    source: Source,
    found: Vec<Word>,
}

impl Ports {
    /// The next question goes to the system, however short ago the last was.
    pub fn hurry(&mut self) {
        self.asked = None;
    }

    /// Whether to ask again.
    pub fn due(&self, now: Instant) -> bool {
        self.asked.is_none_or(|at| now.duration_since(at) >= EVERY)
    }

    /// Which there are, no older than half a minute. `container` knows the
    /// names of containers by their identity.
    pub fn read(
        &mut self,
        now: Instant,
        container: impl Fn(&str) -> Option<String>,
    ) -> io::Result<Vec<Word>> {
        if self.due(now) {
            self.found.clear();
            self.asked = Some(now);
            let (all, moment) = self.source.read(container)?;
            self.found = words(all, &moment);
        }
        Ok(self.found.clone())
    }
}

/// A word for each port. Those that the system gives out for the `moment`
/// are left out: they are other ones after each start.
fn words(all: Vec<Open>, moment: &RangeInclusive<u16>) -> Vec<Word> {
    let mut ports: BTreeMap<(u16, bool), (bool, BTreeSet<String>)> = BTreeMap::new();
    for open in all {
        if open.port == 0 || (moment.contains(&open.port) && !(open.udp && open.port == WIREGUARD)) {
            continue;
        }
        let (network, programs) = ports.entry((open.port, open.udp)).or_default();
        *network |= !open.address.to_canonical().is_loopback();
        programs.extend(open.program.as_deref().map(top::clean));
    }
    ports
        .into_iter()
        .take(MOST)
        .map(|((port, udp), (network, programs))| {
            let mut text = if network {
                "open to the network"
            } else {
                "this server only"
            }
            .to_owned();
            if !programs.is_empty() {
                let programs: Vec<String> = programs.into_iter().collect();
                text.push_str(", ");
                text.push_str(&programs.join(" and "));
            }
            let instance = format!("{port}/{}", if udp { "udp" } else { "tcp" });
            Word::of(catalog::LISTENING_PORT, &instance, &text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(udp: bool, address: [u8; 4], port: u16, program: Option<&str>) -> Open {
        Open {
            udp,
            address: address.into(),
            port,
            program: program.map(str::to_owned),
        }
    }

    #[test]
    fn each_port_has_a_word() {
        let six = Open {
            address: IpAddr::from([0u8; 16]),
            ..open(false, [0; 4], 443, Some("nginx"))
        };
        let mapped = "::ffff:127.0.0.1".parse().expect("an address");
        let words = words(
            vec![
                six,
                open(false, [127, 0, 0, 1], 443, Some("a,b")),
                open(false, [127, 0, 0, 1], 5432, Some("postgresql")),
                Open {
                    address: mapped,
                    ..open(false, [0; 4], 25, None)
                },
                open(true, [10, 0, 0, 5], 53, None),
                open(false, [0; 4], 53, Some("dns")),
                open(true, [0; 4], 40_000, Some("for a moment")),
                open(true, [0; 4], WIREGUARD, None),
                open(false, [0; 4], WIREGUARD, None),
                open(true, [0; 4], 0, None),
            ],
            &(32_768..=60_999),
        );
        let words: Vec<(&str, &str)> = words
            .iter()
            .map(|w| (w.instance.as_str(), w.text.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                ("25/tcp", "this server only"),
                ("53/tcp", "open to the network, dns"),
                ("53/udp", "open to the network"),
                ("443/tcp", "open to the network, a?b and nginx"),
                ("5432/tcp", "this server only, postgresql"),
                ("51820/udp", "open to the network"),
            ]
        );
    }

    #[test]
    fn this_system_says_which_are_open() {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").expect("a port");
        let mut source: Source = Default::default();
        let (all, moment) = source.read(|_| None).expect("readable");
        for (udp, at) in [(false, tcp.local_addr()), (true, udp.local_addr())] {
            let at = at.expect("an address");
            assert!(moment.contains(&at.port()), "{at} in {moment:?}");
            let there = |o: &Open| (o.udp, o.address, o.port) == (udp, at.ip(), at.port());
            assert!(all.iter().any(there), "{at} in {all:?}");
        }
    }
}
