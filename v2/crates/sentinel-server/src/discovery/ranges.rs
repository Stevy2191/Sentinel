//! Which addresses a scan may touch, and no others.

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;

/// Most addresses in one scan: a /16.
pub const MOST: u32 = 65_536;

/// Never scanned, whoever asks: this server itself, addresses of a cable
/// (cloud servers keep secrets at 169.254.169.254), many at once, and none.
const NEVER: [(Ipv4Addr, u8, &str); 5] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8, "is no address of a device"),
    (Ipv4Addr::new(127, 0, 0, 0), 8, "is Sentinel's own server"),
    (Ipv4Addr::new(169, 254, 0, 0), 16, "is only good on its own cable"),
    (Ipv4Addr::new(224, 0, 0, 0), 4, "is for many devices at once"),
    (Ipv4Addr::new(240, 0, 0, 0), 4, "is not in use anywhere"),
];
/// Private ones: RFC 1918, and those that providers and VPNs share.
const PRIVATE: [(Ipv4Addr, u8); 4] = [
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
];

/// First and last address.
type Span = (u32, u32);

fn span(net: Ipv4Addr, prefix: u8) -> Span {
    let first = u32::from(net);
    (
        first,
        first | u32::MAX.checked_shr(u32::from(prefix)).unwrap_or(0),
    )
}

/// Reads `10.20.0.0/24`, `10.20.0.5`, `10.20.0.5-10.20.0.90` or
/// `10.20.0.5-90`. The first and last address of a network are no devices,
/// unless they are typed out.
fn read(text: &str) -> Result<Span, String> {
    let text = text.trim();
    if text.contains(':') {
        return Err(format!(
            "{text}: IPv6 is not scanned; its networks are too large."
        ));
    }
    let wrong = || format!("{text}: write it like 10.20.0.0/24, 10.20.0.5 or 10.20.0.5-10.20.0.90.");
    let one = |t: &str| t.trim().parse::<Ipv4Addr>().map_err(|_| wrong());
    if text.contains('/') {
        let net = text.parse::<Ipv4Net>().map_err(|_| wrong())?.trunc();
        let (first, last) = span(net.network(), net.prefix_len());
        return Ok(if net.prefix_len() < 31 {
            (first + 1, last - 1)
        } else {
            (first, last)
        });
    }
    let Some((from, to)) = text.split_once('-') else {
        return one(text).map(|a| (u32::from(a), u32::from(a)));
    };
    let from = one(from)?;
    let to = if let Ok(n) = to.trim().parse::<u8>() {
        let [a, b, c, _] = from.octets();
        Ipv4Addr::new(a, b, c, n)
    } else {
        one(to)?
    };
    if to < from {
        return Err(format!("{text}: the second address comes before the first."));
    }
    Ok((u32::from(from), u32::from(to)))
}

/// In order, with those that touch as one.
fn merged(mut all: Vec<Span>) -> Vec<Span> {
    all.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for (first, last) in all {
        match out.last_mut() {
            Some(l) if first <= l.1.saturating_add(1) => l.1 = l.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// The addresses of a scan, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranges {
    spans: Vec<Span>,
}

/// What is wrong with what was typed: with the ranges, or with what to leave
/// out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    /// The ranges.
    Ranges(String),
    /// What to leave out.
    Exclusions(String),
}

impl Ranges {
    /// Reads them.
    pub fn read(ranges: &[String], exclusions: &[String]) -> Result<Self, Wrong> {
        let all = |texts: &[String]| texts.iter().map(|t| read(t)).collect::<Result<Vec<_>, _>>();
        let wanted = all(ranges).map_err(Wrong::Ranges)?;
        for (text, (first, last)) in ranges.iter().zip(&wanted) {
            for (net, prefix, why) in NEVER {
                let never = span(net, prefix);
                if *first <= never.1 && *last >= never.0 {
                    return Err(Wrong::Ranges(format!("{}: {net}/{prefix} {why}.", text.trim())));
                }
            }
        }
        // A whole network is left out with its first and last address.
        let whole = |t: &String| match t.trim().parse::<Ipv4Net>() {
            Ok(n) => Ok(span(n.network(), n.prefix_len())),
            Err(_) => read(t),
        };
        let not = merged(
            exclusions
                .iter()
                .map(whole)
                .collect::<Result<_, _>>()
                .map_err(Wrong::Exclusions)?,
        );
        let mut spans = Vec::new();
        for (mut first, last) in merged(wanted) {
            let mut rest = true;
            for (a, b) in &not {
                if *b < first {
                    continue;
                }
                if *a > last {
                    break;
                }
                if *a > first {
                    spans.push((first, a - 1));
                }
                if *b >= last {
                    rest = false;
                    break;
                }
                first = b + 1;
            }
            if rest {
                spans.push((first, last));
            }
        }
        let out = Self { spans };
        match out.spans.iter().map(|(a, b)| u64::from(b - a) + 1).sum::<u64>() {
            0 => Err(Wrong::Ranges("Nothing is left to scan.".to_owned())),
            n if n > u64::from(MOST) => Err(Wrong::Ranges(format!(
                "These are {n} addresses. One scan takes at most {MOST} (a /16); make several."
            ))),
            _ => Ok(out),
        }
    }

    /// How many addresses there are.
    pub fn len(&self) -> u32 {
        self.spans.iter().map(|(a, b)| b - a + 1).sum()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Up to `count` addresses from the one with this number on.
    pub fn from(&self, position: u32, count: usize) -> Vec<Ipv4Addr> {
        let mut skip = position;
        let mut out = Vec::new();
        for (first, last) in &self.spans {
            let size = last - first + 1;
            if skip >= size {
                skip -= size;
                continue;
            }
            out.extend((first + skip..=*last).take(count - out.len()).map(Ipv4Addr::from));
            skip = 0;
            if out.len() >= count {
                break;
            }
        }
        out
    }

    /// Whether this address may be touched.
    pub fn contains(&self, a: Ipv4Addr) -> bool {
        let a = u32::from(a);
        self.spans
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&a))
    }

    /// The first address of the internet in them, which may be somebody
    /// else's.
    pub fn public(&self) -> Option<Ipv4Addr> {
        let private = merged(PRIVATE.map(|(n, p)| span(n, p)).to_vec());
        self.spans.iter().find_map(|(first, last)| {
            let inside = private.iter().any(|(a, b)| a <= first && b >= last);
            (!inside).then(|| {
                let past = private.iter().find(|(a, b)| a <= first && b >= first);
                Ipv4Addr::from(past.map_or(*first, |(_, b)| b + 1))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(ranges: &[&str], not: &[&str]) -> Result<Ranges, Wrong> {
        let own = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Ranges::read(&own(ranges), &own(not))
    }

    fn ip(t: &str) -> Ipv4Addr {
        t.parse().expect("an address")
    }

    #[test]
    fn every_way_to_write_a_range() {
        let r = read(
            &[
                "10.20.1.0/30",
                "10.20.0.5",
                "10.20.0.9-11",
                " 10.20.0.7 - 10.20.0.8 ",
            ],
            &[],
        )
        .expect("fine");
        let all: Vec<String> = r.from(0, 100).iter().map(ToString::to_string).collect();
        assert_eq!(
            all,
            [
                "10.20.0.5",
                "10.20.0.7",
                "10.20.0.8",
                "10.20.0.9",
                "10.20.0.10",
                "10.20.0.11",
                "10.20.1.1",
                "10.20.1.2"
            ]
        );
        assert_eq!(r.len(), 8);
        assert_eq!(r.from(5, 2), [ip("10.20.0.11"), ip("10.20.1.1")]);
        assert!(r.from(8, 5).is_empty());
        assert_eq!(read(&["10.0.0.0/31"], &[]).map(|r| r.len()), Ok(2));
        assert_eq!(read(&["10.20.0.0/16"], &[]).map(|r| r.len()), Ok(65_534));
    }

    #[test]
    fn what_is_left_out_is_never_touched() {
        let not = ["10.20.0.0/28", "10.20.0.100-119", "10.20.0.255", "10.99.0.0/16"];
        let r = read(&["10.20.0.0/24"], &not).expect("fine");
        assert_eq!(r.len(), 254 - 15 - 20);
        for (a, there) in [
            ("10.20.0.15", false),
            ("10.20.0.16", true),
            ("10.20.0.110", false),
        ] {
            assert_eq!(r.contains(ip(a)), there, "{a}");
        }
        assert!(r.from(0, 1000).iter().all(|a| r.contains(*a)));
        assert_eq!(
            read(&["10.20.0.5"], &["10.20.0.0/24"]),
            Err(Wrong::Ranges("Nothing is left to scan.".to_owned()))
        );
    }

    #[test]
    fn some_things_are_refused() {
        for bad in [
            "10.20.0.0/8",
            "127.0.0.1",
            "169.254.169.254",
            "168.0.0.0-170.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "0.0.0.0/0",
            "2001:db8::/120",
            "10.20.0.9-5",
            "10.20.0",
            "core-sw-01",
            "",
        ] {
            assert!(matches!(read(&[bad], &[]), Err(Wrong::Ranges(_))), "{bad}");
        }
        assert!(matches!(
            read(&["10.20.0.0/24"], &["x"]),
            Err(Wrong::Exclusions(_))
        ));
    }

    #[test]
    fn addresses_of_the_internet_are_noticed() {
        let public = |r: &str| read(&[r], &[]).expect("fine").public().map(|a| a.to_string());
        assert_eq!(public("10.20.0.0/16"), None);
        assert_eq!(public("172.31.0.0/24"), None);
        assert_eq!(public("192.0.2.0/24").as_deref(), Some("192.0.2.1"));
        assert_eq!(
            public("192.168.255.250-192.169.0.9").as_deref(),
            Some("192.169.0.0")
        );
    }
}
