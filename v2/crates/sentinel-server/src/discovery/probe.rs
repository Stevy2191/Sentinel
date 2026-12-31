//! Looks at one address: whether anything is there, and then what it says
//! it is. It only reads. Everything that comes back is text from the
//! network.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use sentinel_probes::cert::{self, CertOptions};
use sentinel_probes::dns::{self, DnsQuery};
use sentinel_probes::http::{HttpClient, HttpReport, HttpRequest};
use sentinel_probes::icmp::{PingError, PingOptions, Pinger};
use sentinel_probes::tcp::{self, TcpOptions};
use sentinel_snmp::{Device, Limits, Login, Snmp, SnmpError};
use sentinel_store::certificates::Certificate;
use sentinel_store::discovery::{Found, Identity};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::policy::{self, Look, SNMP};
use super::same;
use crate::api::devices::{kind_word, offers};
use crate::connections::station_names;
use crate::devices::{look, neighbors, profiles, roles, tables};

/// For an answer to a ping, or of a port.
const WAIT: Duration = Duration::from_secs(1);
/// For a web page or a greeting.
const WAIT_LONGER: Duration = Duration::from_secs(4);
/// Pages that lead to another on the same address, one after the other.
const HOPS: usize = 3;
/// Where certificates are looked for: web pages, LDAPS, and the pages of
/// appliances.
pub const TLS_PORTS: [u16; 4] = [443, 636, 8443, 9443];
/// Most names of a certificate that are kept.
const MAX_NAMES: usize = 50;
/// Longest text of a page or a greeting that is kept.
const MAX_TEXT: usize = 128;

static TITLE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<title(?:\s[^>]*)?>(.*?)</title\s*>").ok());

/// A network that tests make up: what is on each port, and nothing else.
/// Nothing is sent to the real one then.
#[derive(Debug, Clone, Default)]
pub struct Made {
    /// Where each port of an address really is.
    pub ports: BTreeMap<(Ipv4Addr, u16), SocketAddr>,
    /// Those that answer to a ping.
    pub pings: BTreeSet<Ipv4Addr>,
    /// Their names in DNS.
    pub names: BTreeMap<Ipv4Addr, String>,
}

/// Lets so many packets a second pass.
#[derive(Debug)]
struct Pace {
    gap: Duration,
    next: Mutex<Instant>,
}

impl Pace {
    fn new(rate: u32) -> Self {
        Self {
            gap: Duration::from_secs(1) / rate.max(1),
            next: Mutex::new(Instant::now()),
        }
    }

    async fn turn(&self) {
        let at = {
            let mut next = self.next.lock().await;
            let at = (*next).max(Instant::now());
            *next = at + self.gap;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

/// Addresses that a device knows, and from what: `lldp`, `cdp` or `arp`.
pub type Nearby = Vec<(Ipv4Addr, &'static str)>;

/// What to do at each address.
#[derive(Debug, Clone, Default)]
pub struct Task {
    /// Keys of what to look for.
    pub look_for: Vec<String>,
    /// Those that get a check.
    pub watch: Vec<String>,
    /// Ask devices whom they know.
    pub nearby: bool,
}

/// What to try on the devices of a folder.
#[derive(Debug, Clone, Default)]
pub struct Keys {
    /// Credentials in the order they are tried.
    pub logins: Vec<(i64, Login)>,
    /// The port of SNMP.
    pub port: u16,
}

/// Looks at addresses.
#[derive(Debug)]
pub struct Eyes {
    snmp: Snmp,
    pinger: Pinger,
    http: HttpClient,
    pace: Pace,
    made: Option<Arc<Made>>,
}

/// One line of plain text that is not too long.
fn line(text: &str) -> Option<String> {
    look::clean(text).map(|t| t.chars().take(MAX_TEXT).collect())
}

/// What a page is called.
fn title(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let found = TITLE.as_ref()?.captures(&text)?.get(1)?.as_str();
    let mut plain = found.to_owned();
    // `&amp;` last: "&amp;lt;" is "&lt;".
    for (code, is) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        plain = plain.replace(code, is);
    }
    line(&plain)
}

/// What a page on an address came to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Page {
    title: Option<String>,
    /// It is there: 200 to 399.
    fine: bool,
    /// It leads to another place, at this address.
    away: Option<String>,
}

impl Eyes {
    /// `rate`: packets a second to addresses that may be nobody's.
    pub fn new(snmp: Snmp, rate: u32, made: Option<Arc<Made>>) -> Result<Self, String> {
        Ok(Self {
            snmp,
            pinger: Pinger::new(),
            http: HttpClient::new().map_err(|e| e.to_string())?,
            pace: Pace::new(rate),
            made,
        })
    }

    /// Where a port of an address is; `None` when there is nothing.
    fn to(&self, a: Ipv4Addr, port: u16) -> Option<SocketAddr> {
        match &self.made {
            None => Some(SocketAddr::from((a, port))),
            Some(m) => m.ports.get(&(a, port)).copied(),
        }
    }

    async fn pings(&self, a: Ipv4Addr) -> Result<bool, PingError> {
        self.pace.turn().await;
        if let Some(m) = &self.made {
            return Ok(m.pings.contains(&a));
        }
        let once = PingOptions {
            count: 1,
            timeout: WAIT,
            ..PingOptions::default()
        };
        Ok(self.pinger.ping(IpAddr::V4(a), once).await?.received > 0)
    }

    async fn accepts(&self, a: Ipv4Addr, port: u16) -> bool {
        self.pace.turn().await;
        let Some(to) = self.to(a, port) else { return false };
        // A port that is refused says nothing: a firewall may answer for
        // addresses that nobody has.
        tcp::check(to.ip(), None, &TcpOptions::new(to.port(), WAIT))
            .await
            .is_ok()
    }

    /// What gave an address away, `ping` or `ports`; `None` when nothing
    /// answers.
    pub async fn alive(&self, a: Ipv4Addr, look_for: &[String]) -> Result<Option<&'static str>, PingError> {
        // Twice: the first packet is often lost while the address is looked up.
        for _ in 0..2 {
            if self.pings(a).await? {
                return Ok(Some("ping"));
            }
        }
        for l in policy::knock(look_for) {
            if self.accepts(a, l.port).await {
                return Ok(Some("ports"));
            }
        }
        Ok(None)
    }

    /// The name in DNS, when it leads back to this address, and the one it
    /// has for Windows.
    async fn names(&self, a: Ipv4Addr) -> (Option<String>, Option<String>) {
        if let Some(m) = &self.made {
            return (m.names.get(&a).cloned(), None);
        }
        let (known, own) = station_names::ask(IpAddr::V4(a)).await;
        let Some((name, rtype)) = known.zip(dns::record_type("A")) else {
            return (None, own);
        };
        let query = DnsQuery {
            name: name.clone(),
            rtype,
            server: None,
            timeout: Duration::from_secs(2),
        };
        let back = dns::lookup(&query)
            .await
            .is_ok_and(|r| r.answers.contains(&a.to_string()));
        (back.then_some(name), own)
    }

    /// Gets a page, and those on the same address that it leads to.
    async fn page(&self, scheme: &str, to: SocketAddr) -> Option<Page> {
        let base = reqwest::Url::parse(&format!("{scheme}://{to}/")).ok()?;
        let mut url = base.clone();
        let mut last: Option<HttpReport> = None;
        for _ in 0..=HOPS {
            // Whether to trust its certificate is another question.
            let ask = HttpRequest {
                follow_redirects: false,
                tls_verify: false,
                ..HttpRequest::get(url.as_str(), WAIT_LONGER)
            };
            let got = self.http.send(&ask).await.ok()?;
            let next = got.location.as_deref().and_then(|l| url.join(l).ok());
            last = Some(got);
            match next {
                Some(n) if n.origin() == base.origin() => url = n,
                Some(n) => {
                    return Some(Page {
                        title: None,
                        fine: true,
                        away: Some(n.scheme().to_owned()),
                    });
                }
                None => break,
            }
        }
        let last = last?;
        Some(Page {
            title: title(&last.body),
            fine: (200..400).contains(&last.status),
            away: None,
        })
    }

    /// The check of something that answers, with what it says of itself.
    async fn service(&self, a: Ipv4Addr, l: &'static Look, dns: Option<&str>) -> Option<Service> {
        if !self.accepts(a, l.port).await {
            return None;
        }
        let to = self.to(a, l.port)?;
        let mut out = Service {
            look: l,
            says: None,
            kind: "tcp",
            params: json!({ "port": l.port }),
            leads_to_https: false,
        };
        match l.key {
            "ssh" => {
                let hello = TcpOptions {
                    expect: Some("SSH-".to_owned()),
                    ..TcpOptions::new(to.port(), WAIT_LONGER)
                };
                let said = tcp::check(to.ip(), None, &hello).await.ok();
                out.says = said.and_then(|r| {
                    let version = r.answer.trim().strip_prefix("SSH-")?;
                    line(version.split_once('-')?.1)
                });
            }
            "http" | "https" => {
                let Some(page) = self.page(l.key, to).await else {
                    return Some(out);
                };
                out.says = page.title;
                out.leads_to_https = page.away.as_deref() == Some("https");
                // A page that asks for a sign-in says 401: its port has to do.
                if page.fine {
                    out.kind = "http";
                    out.params = if l.key == "http" {
                        json!({ "url": format!("http://{a}/") })
                    } else {
                        json!({ "url": "/" })
                    };
                    if page.away.is_some() {
                        out.params["follow_redirects"] = json!(false);
                    }
                    if l.key == "https" && !self.trusted(a, to, dns).await {
                        out.params["tls_verify"] = json!(false);
                    }
                }
            }
            _ => {}
        }
        Some(out)
    }

    /// Whether a check of its page may insist on the certificate.
    async fn trusted(&self, a: Ipv4Addr, to: SocketAddr, dns: Option<&str>) -> bool {
        let options = CertOptions {
            server_name: Some(dns.map_or_else(|| a.to_string(), str::to_owned)),
            ..CertOptions::new(to.port(), WAIT_LONGER)
        };
        let seen = cert::check(to.ip(), dns, &options).await;
        seen.is_ok_and(|r| r.chain_error.is_none())
    }

    /// The certificates that an address shows. `name`: what to ask for.
    pub async fn certificates(&self, a: Ipv4Addr, name: Option<&str>) -> Vec<Certificate> {
        let mut out = Vec::new();
        for port in TLS_PORTS {
            if !self.accepts(a, port).await {
                continue;
            }
            let Some(to) = self.to(a, port) else { continue };
            let asked = name.map_or_else(|| a.to_string(), str::to_owned);
            let options = CertOptions {
                server_name: Some(asked.clone()),
                ..CertOptions::new(to.port(), WAIT_LONGER)
            };
            // What does not speak TLS has none.
            let Ok(r) = cert::check(to.ip(), None, &options).await else {
                continue;
            };
            out.push(Certificate {
                address: a.to_string(),
                port: i32::from(port),
                name: asked,
                subject: line(&r.subject).unwrap_or_default(),
                issuer: line(&r.issuer).unwrap_or_default(),
                names: r.names.iter().filter_map(|n| line(n)).take(MAX_NAMES).collect(),
                not_after: r.not_after,
                key: r.key,
                weak: r.weak,
                self_signed: r.self_signed,
                problem: r.chain_error.as_deref().and_then(line),
            });
        }
        out
    }

    /// Finds out what is at an address that answers, and whom it knows.
    pub async fn look(&self, a: Ipv4Addr, via: &str, task: &Task, keys: &Keys) -> (Found, Nearby) {
        let (look_for, watch) = (&task.look_for, &task.watch);
        let (dns, netbios) = self.names(a).await;
        let mut out = Found {
            is: Identity {
                address: a.to_string(),
                ..Identity::default()
            },
            kind: "device".to_owned(),
            via: vec![via.to_owned()],
            netbios,
            ..Found::default()
        };
        let watched = |key: &str| watch.iter().any(|w| w == key);
        let mut checks = Vec::new();
        let mut nearby = Nearby::new();
        if via == "ping" {
            checks.push(json!({ "name": "Ping", "kind": "icmp", "params": {} }));
        }
        if look_for.iter().any(|k| k == SNMP)
            && let Some(to) = self.to(a, keys.port)
        {
            let mut no_data = None;
            for (id, login) in &keys.logins {
                let (offered, mut said, knows) = match self.ask(to, login, task.nearby).await {
                    Ok(got) => got,
                    Err(e) => {
                        no_data = no_data.or((e == SnmpError::NoData).then_some(e));
                        continue;
                    }
                };
                said.is.address.clone_from(&out.is.address);
                said.is.addresses.remove(&out.is.address);
                (out.is, out.facts, out.kind, out.profile) = (said.is, said.facts, said.kind, said.profile);
                out.credential_id = Some(*id);
                nearby = knows;
                out.via.push(SNMP.to_owned());
                out.services.push(SNMP.to_owned());
                if watched(SNMP) {
                    checks.extend(offered);
                }
                break;
            }
            // Something is there, and people should know why it says nothing.
            if let (None, Some(e)) = (out.credential_id, no_data) {
                out.via.push(SNMP.to_owned());
                out.facts.insert("snmp".to_owned(), e.to_string());
            }
        }
        let mut answers = Vec::new();
        for l in policy::over_tcp(look_for) {
            answers.extend(self.service(a, l, dns.as_deref()).await);
        }
        let https = answers.iter().any(|s| s.look.key == "https") && watched("https");
        for s in answers {
            out.services.push(s.look.key.to_owned());
            if let Some(says) = s.says {
                // The page over HTTPS comes first.
                let about = if s.look.key == "ssh" { "ssh" } else { "web" };
                out.facts.entry(about.to_owned()).or_insert(says);
            }
            // A page that only leads to the other one needs no check of its own.
            if watched(s.look.key) && !(s.leads_to_https && https) {
                checks.push(json!({ "name": s.look.name, "kind": s.kind, "params": s.params }));
            }
        }
        out.dns = dns;
        out.checks = Value::Array(checks);
        (out, nearby)
    }

    /// Asks over SNMP: the checks that are recommended, who it is, and whom
    /// it knows.
    async fn ask(
        &self,
        to: SocketAddr,
        login: &Login,
        nearby: bool,
    ) -> Result<(Vec<Value>, Found, Nearby), SnmpError> {
        let limits = Limits {
            timeout: Duration::from_millis(1500),
            deadline: Duration::from_secs(20),
            ..Limits::default()
        };
        let mut device = self.snmp.device(to, login, limits).await?;
        let seen = look::look(&mut device, &profiles::current(), false).await?;
        // What it does not know of these is no reason to give up.
        let chassis = neighbors::chassis(&mut device).await.unwrap_or_default();
        let own = roles::own_addresses(&mut device).await.unwrap_or_default();
        let checks = recommended(&mut device, &seen).await;
        let knows = if nearby {
            whom_it_knows(&mut device).await
        } else {
            Nearby::new()
        };
        let mut facts = seen.facts;
        for (name, v) in [
            ("name", seen.name),
            ("location", seen.location),
            ("contact", seen.contact),
            ("description", seen.description),
        ] {
            facts.extend(v.map(|v| (name.to_owned(), v)));
        }
        let found = Found {
            is: Identity {
                address: String::new(),
                addresses: own.iter().map(ToString::to_string).collect(),
                mac: None,
                serial: facts.get("serial").filter(|s| same::tells(s)).cloned(),
                chassis: chassis.map(|c| c.chars().take(255).collect()),
            },
            facts,
            kind: seen.kind.map_or("device", kind_word).to_owned(),
            profile: Some(seen.profile),
            ..Found::default()
        };
        Ok((checks, found, knows))
    }
}

/// Something that answers on a port.
struct Service {
    look: &'static Look,
    /// What it says of itself.
    says: Option<String>,
    kind: &'static str,
    params: Value,
    leads_to_https: bool,
}

/// The neighbors of a device, and then those in its ARP table.
async fn whom_it_knows(device: &mut Device) -> Nearby {
    let mut out = Nearby::new();
    if let Ok(said) = neighbors::read(device, &BTreeMap::new()).await {
        for h in said.heard {
            let via = if h.protocol == "cdp" { "cdp" } else { "lldp" };
            let address = h.address.and_then(|a| a.parse().ok());
            out.extend(address.map(|a| (a, via)));
        }
    }
    if let Ok(all) = tables::known_addresses(device).await {
        out.extend(all.into_iter().map(|a| (a, "arp")));
    }
    out
}

async fn recommended(device: &mut Device, seen: &look::Found) -> Vec<Value> {
    let all = offers(device, &seen.profile, seen.uptime).await;
    all.into_iter()
        .filter(|o| o.recommend == "watch")
        .map(|o| json!({ "name": o.name, "kind": "snmp", "params": o.params }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_plain_text() {
        let t = |s: &str| title(s.as_bytes());
        assert_eq!(
            t("<html><TITLE lang=en>\n Printer &amp; copier\n</TITLE>").as_deref(),
            Some("Printer & copier")
        );
        assert_eq!(t("<title>a &amp;lt;b</title>").as_deref(), Some("a &lt;b"));
        assert_eq!(t("<title> </title>"), None);
        assert_eq!(t("no title"), None);
        assert_eq!(
            t(&format!("<title>{}</title>", "é".repeat(500))).map(|t| t.chars().count()),
            Some(MAX_TEXT)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_more_packets_than_allowed() {
        let pace = Pace::new(100);
        let start = Instant::now();
        for _ in 0..101 {
            pace.turn().await;
        }
        assert_eq!(start.elapsed(), Duration::from_secs(1));
    }
}
