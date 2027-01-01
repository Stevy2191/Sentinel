//! Clone host: what named the old host names the new one. A copied check
//! that says `https://10.20.0.80/` must ask the clone, not the host it was
//! copied from. Only whole addresses and names are replaced, never text
//! that merely contains one. Developer notes: `v2/docs/dev/bulk-edit.md`.

use std::net::{IpAddr, SocketAddr};

use serde_json::{Map, Value, json};

use crate::services::ServiceKind;

/// One host's address and names, and another's to put in their place.
#[derive(Debug, Clone, Default)]
pub struct Repoint {
    old_ips: Vec<IpAddr>,
    old_name: String,
    old_dns: Option<String>,
    ip: Option<IpAddr>,
    dns: Option<String>,
}

fn parsed(ip: &str) -> Option<IpAddr> {
    ip.trim().parse().ok()
}

fn plain(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}

impl Repoint {
    /// From a host (its name, addresses and DNS name) to one with this
    /// address and DNS name.
    pub fn new<'a>(
        old_name: &str,
        old_addresses: impl IntoIterator<Item = &'a str>,
        old_dns: Option<&str>,
        address: Option<&str>,
        dns_name: Option<&str>,
    ) -> Self {
        Self {
            old_ips: old_addresses.into_iter().filter_map(parsed).collect(),
            old_name: plain(old_name),
            old_dns: old_dns.map(plain),
            ip: address.and_then(parsed),
            dns: dns_name.map(plain),
        }
    }

    fn was_ip(&self, text: &str) -> bool {
        parsed(text).is_some_and(|ip| self.old_ips.contains(&ip))
    }

    fn was_dns(&self, text: &str) -> bool {
        self.old_dns.as_deref() == Some(plain(text).as_str())
    }

    /// The same kind of address if the new host has one, else the other.
    fn swap(&self, host: &str) -> Option<String> {
        let ip = self.ip.map(|ip| ip.to_string());
        if self.was_ip(host) {
            ip.or_else(|| self.dns.clone())
        } else if self.was_dns(host) || plain(host) == self.old_name {
            self.dns.clone().or(ip)
        } else {
            None
        }
    }

    /// A web address with the old host in it, naming the new one; `None`
    /// when it names something else (or is a path).
    pub fn url(&self, url: &str) -> Option<String> {
        let start = url.find("://")? + 3;
        let end = url[start..]
            .find(['/', '?', '#'])
            .map_or(url.len(), |n| start + n);
        let start = url[start..end].rfind('@').map_or(start, |n| start + n + 1);
        let authority = self.authority(&url[start..end])?;
        Some(format!("{}{authority}{}", &url[..start], &url[end..]))
    }

    /// `host`, `host:port` or `[v6]:port`.
    fn authority(&self, text: &str) -> Option<String> {
        let (host, port) = match text.strip_prefix('[') {
            Some(v6) => v6.split_once(']')?,
            None => text.split_at(text.find(':').unwrap_or(text.len())),
        };
        let host = self.swap(host)?;
        Some(if host.contains(':') {
            format!("[{host}]{port}")
        } else {
            format!("{host}{port}")
        })
    }

    /// Changes a service's settings to check the new host. When a setting
    /// has nothing to put in its place, says what is missing: the service
    /// would go on checking the old host.
    pub fn params(&self, kind: ServiceKind, params: &mut Value) -> Result<(), &'static str> {
        let Some(p) = params.as_object_mut() else {
            return Ok(());
        };
        match kind {
            ServiceKind::Http => self.http(p),
            ServiceKind::Tcp | ServiceKind::Tls => self.server_name(p),
            ServiceKind::Dns => return self.dns(p),
            ServiceKind::Domain => return self.domain(p),
            // One with an address of its own goes on asking that.
            ServiceKind::Icmp
            | ServiceKind::Latency
            | ServiceKind::Vendor
            | ServiceKind::Push
            | ServiceKind::Snmp
            | ServiceKind::Date
            | ServiceKind::Group
            | ServiceKind::Moved
            | ServiceKind::Config
            | ServiceKind::Agent
            | ServiceKind::Media
            | ServiceKind::Virt
            | ServiceKind::SelfCheck => {}
        }
        Ok(())
    }

    fn http(&self, p: &mut Map<String, Value>) {
        if let Some(url) = p.get("url").and_then(Value::as_str).and_then(|u| self.url(u)) {
            p.insert("url".to_owned(), json!(url));
        }
        if let Some(headers) = p.get_mut("headers").and_then(Value::as_object_mut) {
            for (k, v) in headers.iter_mut() {
                if k.eq_ignore_ascii_case("host")
                    && let Some(host) = v.as_str().and_then(|h| self.authority(h))
                {
                    *v = json!(host);
                }
            }
        }
    }

    /// Without one, the check uses the host's DNS name.
    fn server_name(&self, p: &mut Map<String, Value>) {
        let ours = p
            .get("server_name")
            .and_then(Value::as_str)
            .is_some_and(|n| self.swap(n).is_some());
        if ours {
            match &self.dns {
                Some(dns) => p.insert("server_name".to_owned(), json!(dns)),
                None => p.remove("server_name"),
            };
        }
    }

    fn dns(&self, p: &mut Map<String, Value>) -> Result<(), &'static str> {
        if let Some(text) = p.get("server").and_then(Value::as_str) {
            let text = text.trim();
            let (ip, port) = match text.parse::<SocketAddr>() {
                Ok(a) => (Some(a.ip()), Some(a.port())),
                Err(_) => (parsed(text), None),
            };
            if ip.is_some_and(|ip| self.old_ips.contains(&ip)) {
                let new = self.ip.ok_or("set the DNS server to ask")?;
                let new = match port {
                    Some(port) => SocketAddr::new(new, port).to_string(),
                    None => new.to_string(),
                };
                p.insert("server".to_owned(), json!(new));
            }
        }
        // Without a name, the check looks up the host itself.
        let own = match p.get("name").and_then(Value::as_str) {
            None => true,
            Some(name) => match self.swap(name) {
                Some(new) => {
                    p.insert("name".to_owned(), json!(new));
                    true
                }
                None => false,
            },
        };
        // Another name's answers are the same whoever asks.
        if own && let Some(expect) = p.get_mut("expect").and_then(Value::as_array_mut) {
            for v in expect {
                let Some(text) = v.as_str() else { continue };
                if self.was_ip(text) {
                    *v = json!(self.ip.ok_or("set the answer to expect")?.to_string());
                } else if self.was_dns(text) {
                    *v = json!(self.dns.clone().ok_or("set the answer to expect")?);
                }
            }
        }
        Ok(())
    }

    fn domain(&self, p: &mut Map<String, Value>) -> Result<(), &'static str> {
        let own = match p.get("domain").and_then(Value::as_str) {
            None => self.old_dns.is_some(),
            Some(d) => self.was_dns(d),
        };
        if own {
            if self.dns.is_none() {
                return Err("set the domain to watch");
            }
            // Without one, the check takes it from the host's DNS name.
            p.remove("domain");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repoint(address: Option<&str>, dns: Option<&str>) -> Repoint {
        Repoint::new(
            "Web-01",
            ["10.20.0.80", "fd00::80"],
            Some("web-01.example.org"),
            address,
            dns,
        )
    }

    fn moved(r: &Repoint, kind: ServiceKind, mut params: Value) -> Value {
        r.params(kind, &mut params).unwrap_or_else(|e| panic!("{e}"));
        params
    }

    #[test]
    fn urls_name_the_new_host() {
        let both = repoint(Some("10.20.0.81"), Some("web-02.example.org"));
        for (from, to) in [
            ("https://10.20.0.80:8006", "https://10.20.0.81:8006"),
            (
                "http://WEB-01.example.org./a?b=10.20.0.80#c",
                "http://web-02.example.org/a?b=10.20.0.80#c",
            ),
            ("https://web-01/", "https://web-02.example.org/"),
            ("https://[fd00::80]:8443/x", "https://10.20.0.81:8443/x"),
        ] {
            assert_eq!(both.url(from).as_deref(), Some(to), "{from}");
        }
        for other in [
            "/health",
            "https://10.20.0.8/",
            "https://10.20.0.801/",
            "https://www.example.org/web-01",
            "https://web-01.example.org.example.com/",
            "https://{address}:8006",
        ] {
            assert_eq!(both.url(other), None, "{other}");
        }
        // Whatever the new host has.
        assert_eq!(
            repoint(Some("fd00::81"), None)
                .url("https://web-01.example.org:8443/")
                .as_deref(),
            Some("https://[fd00::81]:8443/")
        );
        assert_eq!(
            repoint(None, Some("web-02.example.org"))
                .url("https://10.20.0.80/")
                .as_deref(),
            Some("https://web-02.example.org/")
        );
    }

    #[test]
    fn settings_check_the_new_host() {
        let both = repoint(Some("10.20.0.81"), Some("web-02.example.org"));
        let ip = repoint(Some("10.20.0.81"), None);
        let dns = repoint(None, Some("web-02.example.org"));
        assert_eq!(
            moved(
                &both,
                ServiceKind::Http,
                json!({"url": "https://10.20.0.80/", "headers": {"Host": "web-01.example.org", "X-A": "10.20.0.80"}, "keyword": "web-01"})
            ),
            json!({"url": "https://10.20.0.81/", "headers": {"Host": "web-02.example.org", "X-A": "10.20.0.80"}, "keyword": "web-01"})
        );
        let tls = json!({"port": 8443, "server_name": "web-01.example.org"});
        assert_eq!(
            moved(&both, ServiceKind::Tls, tls.clone())["server_name"],
            "web-02.example.org"
        );
        assert_eq!(moved(&ip, ServiceKind::Tls, tls), json!({"port": 8443}));
        let shared = json!({"port": 443, "server_name": "www.example.org"});
        assert_eq!(moved(&both, ServiceKind::Tcp, shared.clone()), shared);

        // The host's own name, and what it should be.
        assert_eq!(
            moved(
                &both,
                ServiceKind::Dns,
                json!({"name": "web-01.example.org", "expect": ["10.20.0.80", "10.20.0.7"]})
            ),
            json!({"name": "web-02.example.org", "expect": ["10.20.0.81", "10.20.0.7"]})
        );
        // Another name, asked of this host.
        assert_eq!(
            moved(
                &both,
                ServiceKind::Dns,
                json!({"name": "www.example.org", "server": "10.20.0.80:5353", "expect": ["10.20.0.80"]})
            ),
            json!({"name": "www.example.org", "server": "10.20.0.81:5353", "expect": ["10.20.0.80"]})
        );
        assert!(
            dns.params(ServiceKind::Dns, &mut json!({"server": "10.20.0.80"}))
                .is_err()
        );
        assert!(
            dns.params(ServiceKind::Dns, &mut json!({"expect": ["10.20.0.80"]}))
                .is_err()
        );

        let own = json!({"domain": "web-01.example.org", "warn_days": 40});
        assert_eq!(
            moved(&both, ServiceKind::Domain, own.clone()),
            json!({"warn_days": 40})
        );
        assert!(ip.params(ServiceKind::Domain, &mut own.clone()).is_err());
        assert!(ip.params(ServiceKind::Domain, &mut json!({})).is_err());
        let other = json!({"domain": "example.com"});
        assert_eq!(moved(&ip, ServiceKind::Domain, other.clone()), other);
    }
}
