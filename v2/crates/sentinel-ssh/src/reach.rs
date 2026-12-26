//! Ping and traceroute from a device: what is typed, and what the answers of
//! each maker say. Only checked values, an address and nothing else, get into
//! these commands.

use std::net::Ipv4Addr;
use std::time::Duration;

use crate::commands::System;
use crate::error::SshError;

/// What to find out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Pings, one after the other.
    Ping {
        /// How many.
        count: u16,
        /// From one to the next, at least.
        every: Duration,
    },
    /// The way there.
    Trace,
}

/// From where to where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    /// The target.
    pub to: Ipv4Addr,
    /// One of the device's own addresses, such as that of a VLAN; the device
    /// chooses without.
    pub from: Option<Ipv4Addr>,
}

/// A step on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// 1 for the first router.
    pub number: u8,
    /// Who answered.
    pub addresses: Vec<Ipv4Addr>,
    /// Round trips (ms); `None` for those without an answer.
    pub times_ms: Vec<Option<f64>>,
}

/// What came so far.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The next ping: its round trip (ms), or `None` when it got lost.
    Ping(Option<f64>),
    /// All steps so far.
    Steps(Vec<Step>),
    /// Everything typed and answered so far, word for word.
    Said(Vec<String>),
}

/// Lines to type for one ping: what is set first, then the ping.
pub(crate) fn ping(system: System, way: Way) -> Vec<String> {
    let Way { to, from } = way;
    match system {
        System::CiscoIos => vec![format!("ping ip {to} repeat 1 timeout 2{}", source(from))],
        System::EdgeSwitch => vec![format!("ping {to} count 1{}", source(from))],
        System::FortiGate | System::FortiSwitch => {
            let mut all = vec![
                "execute ping-options repeat-count 1".to_owned(),
                "execute ping-options timeout 2".to_owned(),
            ];
            all.extend(from.map(|f| format!("execute ping-options source {f}")));
            all.push(format!("execute ping {to}"));
            all
        }
    }
}

/// Lines to type for a traceroute.
pub(crate) fn trace(system: System, way: Way) -> Vec<String> {
    let Way { to, from } = way;
    match system {
        // Older versions take nothing but the address.
        System::CiscoIos | System::EdgeSwitch => vec![format!("traceroute {to}{}", source(from))],
        System::FortiGate | System::FortiSwitch => from
            .map(|f| format!("execute traceroute-options source {f}"))
            .into_iter()
            .chain([format!("execute traceroute {to}")])
            .collect(),
    }
}

fn source(from: Option<Ipv4Addr>) -> String {
    from.map(|f| format!(" source {f}")).unwrap_or_default()
}

/// Everything that can be typed for these two, for the list in the tests.
pub fn all(system: System, way: Way) -> Vec<String> {
    let mut all = ping(system, way);
    all.extend(trace(system, way));
    all
}

/// The number at the start of a text.
fn number(text: &str) -> Option<f64> {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

/// The answer to one ping: its round trip, or `None` when it got lost.
/// Anything else is no answer to a ping, and must not count as lost.
pub(crate) fn ping_answer(lines: &[String]) -> Result<Option<f64>, SshError> {
    if let Some(ms) = round_trip(lines) {
        return Ok(Some(ms));
    }
    let lost = lines.iter().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("success rate is 0 percent")
            || l.contains("100% packet loss")
            || l.contains("100% loss")
            || l.contains("timed out")
            || l.contains("unreachable")
            || l.contains("no response")
    });
    if lost { Ok(None) } else { Err(SshError::Unreadable) }
}

fn round_trip(lines: &[String]) -> Option<f64> {
    lines.iter().find_map(|l| {
        // "round-trip min/avg/max = 1/2/4 ms"
        if let Some((_, times)) = l.split_once("min/avg/max = ") {
            return number(times.split('/').nth(1)?);
        }
        // "time=0.3 ms", "time= 5278 usec."
        let (_, time) = l.split_once("time=").or_else(|| l.split_once("time ="))?;
        let ms = number(time)?;
        Some(if time.contains("usec") { ms / 1000.0 } else { ms })
    })
}

/// The steps in the answer to a traceroute.
pub(crate) fn steps(lines: &[String]) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for line in lines {
        let (addresses, times) = read(line);
        let first = line.split_whitespace().next().and_then(|t| t.parse::<u8>().ok());
        if first.is_some_and(|n| usize::from(n) == steps.len() + 1) {
            steps.push(Step {
                number: first.unwrap_or_default(),
                addresses,
                times_ms: times,
            });
        } else if first.is_none()
            && !addresses.is_empty()
            && !times.is_empty()
            && let Some(last) = steps.last_mut()
        {
            // Another router at the same step has a line of its own.
            last.addresses.extend(addresses);
            last.times_ms.extend(times);
        }
    }
    steps
}

/// The addresses and times in a line.
fn read(line: &str) -> (Vec<Ipv4Addr>, Vec<Option<f64>>) {
    let (mut addresses, mut times) = (Vec::new(), Vec::new());
    let mut waiting = None;
    // "[MPLS: Label 16 Exp 0]" has numbers of its own.
    let mut inside = false;
    for word in line.split_whitespace() {
        if word.starts_with('[') {
            inside = true;
        }
        if inside {
            inside = !word.ends_with(']');
            continue;
        }
        let bare = word.trim_matches(['(', ')', '<', '>', ',']);
        if let Ok(address) = bare.parse() {
            if !addresses.contains(&address) {
                addresses.push(address);
            }
        } else if word == "*" {
            times.push(None);
        } else if word.starts_with("ms") {
            times.extend(waiting.take().map(Some));
        } else {
            waiting = word.parse().ok();
        }
    }
    (addresses, times)
}

/// Nobody answered at the last steps, and most likely nobody will.
pub(crate) fn hopeless(steps: &[Step]) -> bool {
    steps.len() >= 5
        && steps
            .iter()
            .rev()
            .take(5)
            .all(|s| s.addresses.is_empty() && s.times_ms.iter().all(Option::is_none))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(ToOwned::to_owned).collect()
    }

    #[test]
    fn pings_of_every_maker() {
        let cisco = "Type escape sequence to abort.\nSending 1, 100-byte ICMP Echos to 10.20.0.5, timeout is 2 seconds:\n!\nSuccess rate is 100 percent (1/1), round-trip min/avg/max = 4/4/4 ms";
        assert_eq!(round_trip(&lines(cisco)), Some(4.0));
        assert_eq!(round_trip(&lines(".\nSuccess rate is 0 percent (0/1)")), None);
        let forti = "PING 10.20.0.5 (10.20.0.5): 56 data bytes\n64 bytes from 10.20.0.5: icmp_seq=0 ttl=64 time=0.3 ms\n\n--- 10.20.0.5 ping statistics ---\n1 packets transmitted, 1 packets received, 0% packet loss\nround-trip min/avg/max = 0.3/0.3/0.3 ms";
        assert_eq!(round_trip(&lines(forti)), Some(0.3));
        let edge =
            "Pinging 10.20.0.5 with 0 bytes of data:\n\nReply From 10.20.0.5: icmp_seq = 0. time= 5278 usec.";
        assert_eq!(round_trip(&lines(edge)), Some(5.278));
        assert_eq!(round_trip(&lines("Request timed out.")), None);
    }

    #[test]
    fn a_strange_answer_is_no_lost_ping() {
        let lost = |text: &str| ping_answer(&lines(text));
        for text in [
            ".\nSuccess rate is 0 percent (0/1)",
            "1 packets transmitted, 0 packets received, 100% packet loss",
            "Request timed out.",
        ] {
            assert!(matches!(lost(text), Ok(None)), "{text}");
        }
        for text in ["", "Success rate is 100 percent (1/1)", "Done."] {
            assert!(matches!(lost(text), Err(SshError::Unreadable)), "{text}");
        }
    }

    #[test]
    fn steps_of_every_maker() {
        let cisco = "Type escape sequence to abort.\nTracing the route to srv.example.org (10.20.40.5)\nVRF info: (vrf in name/id, vrf out name/id)\n  1 core.example.org (10.20.0.1) 4 msec 0 msec 4 msec\n  2 10.20.30.1 [AS 65001] [MPLS: Label 16 Exp 0] 8 msec\n    10.20.30.2 9 msec *\n  3  *  *  *\n  4 10.20.40.5 !H  *  12 msec";
        let got = steps(&lines(cisco));
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].addresses, [Ipv4Addr::new(10, 20, 0, 1)]);
        assert_eq!(got[0].times_ms, [Some(4.0), Some(0.0), Some(4.0)]);
        assert_eq!(got[1].addresses.len(), 2);
        assert_eq!(got[1].times_ms, [Some(8.0), Some(9.0), None]);
        assert_eq!((got[2].addresses.len(), got[2].times_ms.len()), (0, 3));
        assert_eq!(got[3].times_ms, [None, Some(12.0)]);

        let forti = "traceroute to 10.20.40.5 (10.20.40.5), 32 hops max, 3 probe packets per hop, 84 byte packets\n 1  10.20.0.1 <core.example.org>  0.650 ms  0.306 ms  0.222 ms\n 2  * * *";
        let got = steps(&lines(forti));
        assert_eq!(got[0].times_ms, [Some(0.65), Some(0.306), Some(0.222)]);
        assert_eq!(got[1].times_ms, [None; 3]);

        let edge = "Traceroute to 10.20.40.5 ,30 hops max 0 byte packets:\n1 10.20.0.1  708 msec  41 msec  11 msec\n2 10.20.40.5  0 msec  0 msec  0 msec\n\nHop Count = 2 Last TTL = 2 Test attempt = 6 Test Success = 6";
        assert_eq!(steps(&lines(edge)).len(), 2);
    }

    #[test]
    fn five_silent_steps_are_enough() {
        let text: String = (1..=6)
            .map(|n| format!("{n} {}\n", if n == 1 { "10.20.0.1 1 msec" } else { "* * *" }))
            .collect();
        let all = steps(&lines(&text));
        assert!(hopeless(&all) && !hopeless(&all[..5]) && !hopeless(&[]));
    }
}
