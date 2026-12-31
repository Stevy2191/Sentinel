//! What the network tools may ask. Developer notes:
//! `v2/docs/dev/network-tools.md`.

use std::net::IpAddr;

use ipnet::IpNet;

/// Setting: what port and certificate checks may ask besides hosts.
pub const SETTING: &str = "tools.targets";

/// Addresses that no tool ever asks: those by which cloud servers hand out
/// their secrets, this network, and those that mean many computers.
pub fn never(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            ip.octets()[0] == 0
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_link_local()
                || ip.octets() == [100, 100, 100, 200]
        }
        IpAddr::V6(ip) => {
            // An IPv4 address inside an IPv6 one: `64:ff9b::a.b.c.d`, which
            // a gateway turns back, and the old `::a.b.c.d`.
            let s = ip.segments();
            let inside = s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || (s[..6] == [0; 6] && s[6] != 0);
            let [.., a, b, c, d] = ip.octets();
            (inside && never(IpAddr::V4([a, b, c, d].into())))
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unicast_link_local()
                || ip.segments() == [0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254]
        }
    }
}

/// The addresses, networks and names of the setting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Targets {
    nets: Vec<IpNet>,
    /// `example.org`, or `*.example.org`.
    names: Vec<String>,
}

impl Targets {
    /// Reads a list, separated by commas, spaces or new lines.
    ///
    /// # Errors
    /// What is wrong with the first entry that is not right.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut out = Self::default();
        for word in text
            .split([',', ';', ' ', '\n', '\r', '\t'])
            .filter(|w| !w.is_empty())
        {
            let word = word.to_lowercase();
            if let Ok(ip) = word.parse::<IpAddr>() {
                out.nets.push(ip.into());
            } else if word.contains('/') {
                let net: IpNet = word
                    .parse()
                    .map_err(|_| format!("{word} is not a network such as 10.20.0.0/16"))?;
                let least = if net.addr().is_ipv4() { 8 } else { 32 };
                if net.prefix_len() < least {
                    return Err(format!("{word} is too big; /{least} is the biggest network"));
                }
                out.nets.push(net.trunc());
            } else {
                let name = word.strip_prefix("*.").unwrap_or(&word);
                let ok = crate::hosts::dns_name(Some(name)).is_ok_and(|n| n.is_some());
                let looks_like_address = name
                    .rsplit('.')
                    .next()
                    .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()));
                if !ok || looks_like_address || (word.starts_with("*.") && !name.contains('.')) {
                    return Err(format!("{word} is not an address, a network or a DNS name"));
                }
                out.names.push(word.trim_end_matches('.').to_owned());
            }
        }
        Ok(out)
    }

    /// The list as it is stored.
    pub fn text(&self) -> String {
        let nets = self.nets.iter().map(|n| {
            if n.prefix_len() == n.max_prefix_len() {
                n.addr().to_string()
            } else {
                n.to_string()
            }
        });
        nets.chain(self.names.iter().cloned())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether `ip`, typed as `name`, is on it.
    pub fn has(&self, name: &str, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.nets.iter().any(|n| n.contains(&ip))
            || self.names.iter().any(|n| match n.strip_prefix("*.") {
                Some(end) => name.strip_suffix(end).is_some_and(|start| start.ends_with('.')),
                None => n == name,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn a_list_of_addresses_networks_and_names() {
        let t = Targets::read("10.20.5.9/16, 192.0.2.7\nwww.Example.org *.example.net;2001:db8::/48")
            .expect("a list");
        assert_eq!(
            t.text(),
            "10.20.0.0/16, 192.0.2.7, 2001:db8::/48, www.example.org, *.example.net"
        );
        assert_eq!(Targets::read(&t.text()), Ok(t.clone()));
        let away = ip("198.51.100.1");
        assert!(t.has("x", ip("10.20.255.1")) && t.has("x", ip("::ffff:10.20.1.1")));
        assert!(t.has("x", ip("192.0.2.7")) && !t.has("x", ip("192.0.2.8")));
        assert!(t.has("www.example.org", away) && !t.has("a.www.example.org", away));
        assert!(t.has("a.example.net", away) && !t.has("example.net", away));
        assert!(!t.has("badexample.net", away));
        assert!(!Targets::default().has("x", ip("10.20.1.1")));
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, why) in [
            ("0.0.0.0/0", "too big"),
            ("10.0.0.0/7", "too big"),
            ("2000::/3", "too big"),
            ("10.20.0.0/33", "not a network"),
            ("10.20.300.1", "not an address"),
            ("*.org", "not an address"),
            ("a_b!", "not an address"),
        ] {
            let e = Targets::read(text).expect_err(text);
            assert!(e.contains(why), "{text}: {e}");
        }
    }

    #[test]
    fn some_addresses_are_never_asked() {
        for text in [
            "169.254.169.254",
            "::ffff:169.254.169.254",
            "64:ff9b::169.254.169.254",
            "::169.254.169.254",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "100.100.100.200",
            "fd00:ec2::254",
            "fe80::1",
            "ff02::1",
            "::",
        ] {
            assert!(never(ip(text)), "{text}");
        }
        for text in [
            "10.20.1.1",
            "8.8.8.8",
            "2001:db8::1",
            "64:ff9b::8.8.8.8",
            "127.0.0.1",
            "::1",
        ] {
            assert!(!never(ip(text)), "{text}");
        }
    }
}
