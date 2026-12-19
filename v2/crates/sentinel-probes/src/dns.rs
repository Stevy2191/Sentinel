//! DNS: one lookup of one record type, from the system's resolvers or a
//! chosen server, with the answers as text and the time it took; and the
//! SOA serial on each of a zone's name servers, to spot a server that did
//! not get the latest zone. No cache: every check asks again. Judging
//! (expected answers, time limits, serial drift) is the server's job.

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use hickory_resolver::config::{NameServerConfig, ResolveHosts, ResolverConfig};
use hickory_resolver::net::NetError;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::{Name, RData, RecordType};
use hickory_resolver::{Resolver, TokioResolver};

use crate::millis;

/// Record types a check can ask for.
pub const TYPES: [&str; 9] = ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SOA", "PTR", "SRV"];

/// The record type for a word from [`TYPES`].
pub fn record_type(word: &str) -> Option<RecordType> {
    Some(match word.to_ascii_uppercase().as_str() {
        "A" => RecordType::A,
        "AAAA" => RecordType::AAAA,
        "CNAME" => RecordType::CNAME,
        "MX" => RecordType::MX,
        "TXT" => RecordType::TXT,
        "NS" => RecordType::NS,
        "SOA" => RecordType::SOA,
        "PTR" => RecordType::PTR,
        "SRV" => RecordType::SRV,
        _ => return None,
    })
}

/// What to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsQuery {
    /// Name to look up; for PTR an IP address is turned into its reverse
    /// name.
    pub name: String,
    /// Record type.
    pub rtype: RecordType,
    /// Server to ask; the system's resolvers when `None`.
    pub server: Option<SocketAddr>,
    /// Whole lookup.
    pub timeout: Duration,
}

/// What came back.
#[derive(Debug, Clone, PartialEq)]
pub struct DnsReport {
    /// The name asked for (reverse name for PTR).
    pub name: String,
    /// Answers of the type asked for, as text (names without the final
    /// dot), in the order received.
    pub answers: Vec<String>,
    /// Time to the answer (ms).
    pub response_ms: f64,
    /// SOA serial, for SOA lookups.
    pub serial: Option<u32>,
}

/// Why a lookup failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DnsError {
    /// The name does not exist (NXDOMAIN).
    #[error("{0} does not exist (NXDOMAIN)")]
    NoSuchName(String),
    /// The name exists but has no record of this type.
    #[error("{name} has no {rtype} record")]
    NoRecords {
        /// Name.
        name: String,
        /// Type.
        rtype: String,
    },
    /// No answer in time.
    #[error("No DNS answer within {0} seconds")]
    Timeout(u64),
    /// Anything else (refused, server failure, network).
    #[error("The DNS lookup failed: {0}")]
    Failed(String),
    /// The name is not a valid DNS name.
    #[error("{0} is not a valid DNS name")]
    Invalid(String),
}

/// A resolver with no cache, one attempt, and the hosts file ignored.
fn resolver(
    server: Option<SocketAddr>,
    timeout: Duration,
    recursion: bool,
) -> Result<TokioResolver, DnsError> {
    let mut builder = match server {
        Some(addr) => {
            let mut ns = NameServerConfig::udp_and_tcp(addr.ip());
            for c in &mut ns.connections {
                c.port = addr.port();
            }
            Resolver::builder_with_config(
                ResolverConfig::from_name_servers(vec![ns]),
                TokioRuntimeProvider::default(),
            )
        }
        None => Resolver::builder_tokio()
            .map_err(|e| DnsError::Failed(format!("the system's DNS settings could not be read: {e}")))?,
    };
    let o = builder.options_mut();
    o.cache_size = 0;
    o.attempts = 1;
    o.timeout = timeout;
    o.use_hosts_file = ResolveHosts::Never;
    o.recursion_desired = recursion;
    o.preserve_intermediates = false;
    builder.build().map_err(|e| DnsError::Failed(e.to_string()))
}

/// The name to send: an absolute name (no search domains), or the reverse
/// name of an address for PTR.
fn query_name(name: &str, rtype: RecordType) -> Result<Name, DnsError> {
    let trimmed = name.trim();
    if rtype == RecordType::PTR
        && let Ok(ip) = trimmed.parse::<IpAddr>()
    {
        return Ok(Name::from(ip));
    }
    let absolute = if trimmed.ends_with('.') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.")
    };
    Name::from_ascii(&absolute).map_err(|_| DnsError::Invalid(trimmed.to_owned()))
}

/// A record's data as text.
fn text(data: &RData) -> String {
    let name = |n: &Name| n.to_ascii().trim_end_matches('.').to_owned();
    match data {
        RData::CNAME(n) => name(&n.0),
        RData::NS(n) => name(&n.0),
        RData::PTR(n) => name(&n.0),
        RData::MX(mx) => format!("{} {}", mx.preference, name(&mx.exchange)),
        RData::SRV(s) => format!("{} {} {} {}", s.priority, s.weight, s.port, name(&s.target)),
        RData::SOA(s) => format!("{} {} {}", name(&s.mname), name(&s.rname), s.serial),
        other => other.to_string(),
    }
}

fn failure(e: &NetError, name: &str, rtype: RecordType, timeout: Duration) -> DnsError {
    if e.is_nx_domain() {
        DnsError::NoSuchName(name.to_owned())
    } else if e.is_no_records_found() {
        DnsError::NoRecords {
            name: name.to_owned(),
            rtype: rtype.to_string(),
        }
    } else if matches!(e, NetError::Timeout) {
        DnsError::Timeout(timeout.as_secs().max(1))
    } else {
        DnsError::Failed(e.to_string())
    }
}

async fn ask(q: &DnsQuery, recursion: bool) -> Result<DnsReport, DnsError> {
    let name = query_name(&q.name, q.rtype)?;
    let shown = name.to_ascii().trim_end_matches('.').to_owned();
    let r = resolver(q.server, q.timeout, recursion)?;
    let start = Instant::now();
    let lookup = tokio::time::timeout(q.timeout + Duration::from_millis(250), r.lookup(name, q.rtype))
        .await
        .map_err(|_| DnsError::Timeout(q.timeout.as_secs().max(1)))?
        .map_err(|e| failure(&e, &shown, q.rtype, q.timeout))?;
    let response_ms = millis(start.elapsed());
    let mut answers = Vec::new();
    let mut serial = None;
    for rec in lookup.answers().iter().filter(|r| r.record_type() == q.rtype) {
        if let RData::SOA(soa) = &rec.data {
            serial = Some(soa.serial);
        }
        answers.push(text(&rec.data));
    }
    if answers.is_empty() {
        return Err(DnsError::NoRecords {
            name: shown,
            rtype: q.rtype.to_string(),
        });
    }
    Ok(DnsReport {
        name: shown,
        answers,
        response_ms,
        serial,
    })
}

/// Looks up `q.name` and returns the answers of the type asked for.
pub async fn lookup(q: &DnsQuery) -> Result<DnsReport, DnsError> {
    ask(q, true).await
}

/// One name server's SOA serial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSerial {
    /// Name server (as listed in NS).
    pub server: String,
    /// Its serial, or why it could not be read.
    pub serial: Result<u32, String>,
}

/// The SOA serial of `zone` on each of its name servers (from its NS
/// records, found through `q.server` or the system's resolvers). Each
/// server is asked directly, without recursion, on `ns_port` (53 except
/// in tests). At most 8 servers.
pub async fn serials(q: &DnsQuery, ns_port: u16) -> Result<Vec<ServerSerial>, DnsError> {
    let ns = ask(
        &DnsQuery {
            rtype: RecordType::NS,
            ..q.clone()
        },
        true,
    )
    .await?;
    let mut out = Vec::new();
    for server in ns.answers.into_iter().take(8) {
        let ip = match ask(
            &DnsQuery {
                name: server.clone(),
                rtype: RecordType::A,
                ..q.clone()
            },
            true,
        )
        .await
        {
            Ok(a) => a.answers.first().and_then(|t| t.parse::<IpAddr>().ok()),
            Err(_) => None,
        };
        let serial = match ip {
            None => Err(format!("{server} has no address")),
            Some(ip) => ask(
                &DnsQuery {
                    name: q.name.clone(),
                    rtype: RecordType::SOA,
                    server: Some(SocketAddr::new(ip, ns_port)),
                    timeout: q.timeout,
                },
                false,
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.serial.ok_or_else(|| "no SOA serial".to_owned())),
        };
        out.push(ServerSerial { server, serial });
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod testing {
    //! A tiny authoritative DNS server over UDP for tests.

    use std::net::{Ipv4Addr, SocketAddr};

    use hickory_resolver::proto::op::{Message, MessageType, ResponseCode};
    use hickory_resolver::proto::rr::rdata::{A, CNAME, MX, NS, SOA, TXT};
    use hickory_resolver::proto::rr::{Name, RData, Record, RecordType};
    use tokio::net::UdpSocket;

    fn n(s: &str) -> Name {
        Name::from_ascii(s).unwrap_or_default()
    }

    /// Answers for the zone `example.org`; `serial` is this server's SOA
    /// serial and `ns_ip` the address both name servers resolve to.
    fn answer(name: &str, rtype: RecordType, serial: u32, ns: [Ipv4Addr; 2]) -> Option<Vec<RData>> {
        let soa = || {
            RData::SOA(SOA::new(
                n("ns1.example.org."),
                n("hostmaster.example.org."),
                serial,
                3600,
                600,
                86400,
                300,
            ))
        };
        Some(match (name, rtype) {
            ("www.example.org.", RecordType::A) => vec![
                RData::A(A(Ipv4Addr::new(10, 20, 0, 10))),
                RData::A(A(Ipv4Addr::new(10, 20, 0, 11))),
            ],
            ("www.example.org.", _) => Vec::new(),
            ("mail.example.org.", RecordType::A) => vec![RData::A(A(Ipv4Addr::new(10, 20, 0, 25)))],
            ("intranet.example.org.", RecordType::CNAME) => vec![RData::CNAME(CNAME(n("www.example.org.")))],
            ("example.org.", RecordType::MX) => vec![
                RData::MX(MX::new(10, n("mail.example.org."))),
                RData::MX(MX::new(20, n("mail2.example.org."))),
            ],
            ("example.org.", RecordType::TXT) => {
                vec![RData::TXT(
                    TXT::try_new([b"v=spf1 mx -all".to_vec()].into_iter()).ok()?,
                )]
            }
            ("example.org.", RecordType::NS) => vec![
                RData::NS(NS(n("ns1.example.org."))),
                RData::NS(NS(n("ns2.example.org."))),
            ],
            ("example.org.", RecordType::SOA) => vec![soa()],
            ("ns1.example.org.", RecordType::A) => vec![RData::A(A(ns[0]))],
            ("ns2.example.org.", RecordType::A) => vec![RData::A(A(ns[1]))],
            _ => return None,
        })
    }

    /// Serves on `addr` until the test ends.
    pub async fn serve(addr: SocketAddr, serial: u32, ns: [Ipv4Addr; 2]) -> std::io::Result<SocketAddr> {
        let socket = UdpSocket::bind(addr).await?;
        let local = socket.local_addr()?;
        tokio::spawn(async move {
            let mut buf = [0_u8; 1500];
            while let Ok((len, from)) = socket.recv_from(&mut buf).await {
                let Ok(query) = Message::from_vec(&buf[..len]) else {
                    continue;
                };
                let Some(q) = query.queries.first().cloned() else {
                    continue;
                };
                let mut reply = Message::response(query.metadata.id, query.metadata.op_code);
                reply.metadata.message_type = MessageType::Response;
                reply.metadata.authoritative = true;
                reply.metadata.recursion_desired = query.metadata.recursion_desired;
                reply.add_query(q.clone());
                let name = q.name().to_ascii().to_ascii_lowercase();
                match answer(&name, q.query_type(), serial, ns) {
                    Some(data) => {
                        for d in data {
                            reply.add_answer(Record::from_rdata(q.name().clone(), 300, d));
                        }
                        if reply.answers.is_empty() {
                            // NODATA: the zone's SOA in authority.
                            if let Some(soa) = answer("example.org.", RecordType::SOA, serial, ns) {
                                for d in soa {
                                    reply.add_authority(Record::from_rdata(n("example.org."), 300, d));
                                }
                            }
                        }
                    }
                    None => {
                        reply.metadata.response_code = ResponseCode::NXDomain;
                        if let Some(soa) = answer("example.org.", RecordType::SOA, serial, ns) {
                            for d in soa {
                                reply.add_authority(Record::from_rdata(n("example.org."), 300, d));
                            }
                        }
                    }
                }
                if let Ok(bytes) = reply.to_vec() {
                    let _ = socket.send_to(&bytes, from).await;
                }
            }
        });
        Ok(local)
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn q(server: SocketAddr, name: &str, rtype: RecordType) -> DnsQuery {
        DnsQuery {
            name: name.to_owned(),
            rtype,
            server: Some(server),
            timeout: Duration::from_secs(2),
        }
    }

    #[test]
    fn names_and_types() {
        assert_eq!(record_type("mx"), Some(RecordType::MX));
        assert_eq!(record_type("ANY"), None);
        assert_eq!(
            query_name("10.20.0.10", RecordType::PTR).map(|n| n.to_ascii()),
            Ok("10.0.20.10.in-addr.arpa.".to_owned())
        );
        assert_eq!(
            query_name("www.example.org", RecordType::A).map(|n| n.to_ascii()),
            Ok("www.example.org.".to_owned())
        );
        assert!(query_name("bad name!", RecordType::A).is_err());
    }

    #[tokio::test]
    async fn answers_by_type() -> Result<(), Box<dyn std::error::Error>> {
        let ns = [Ipv4Addr::LOCALHOST; 2];
        let s = testing::serve("127.0.0.1:0".parse()?, 2026121901, ns).await?;
        let a = lookup(&q(s, "www.example.org", RecordType::A)).await?;
        assert_eq!(a.answers, vec!["10.20.0.10", "10.20.0.11"]);
        assert_eq!(a.name, "www.example.org");
        let mx = lookup(&q(s, "example.org", RecordType::MX)).await?;
        assert_eq!(mx.answers, vec!["10 mail.example.org", "20 mail2.example.org"]);
        let txt = lookup(&q(s, "example.org", RecordType::TXT)).await?;
        assert_eq!(txt.answers, vec!["v=spf1 mx -all"]);
        let soa = lookup(&q(s, "example.org", RecordType::SOA)).await?;
        assert_eq!(soa.serial, Some(2026121901));
        let cname = lookup(&q(s, "intranet.example.org", RecordType::CNAME)).await?;
        assert_eq!(cname.answers, vec!["www.example.org"]);

        assert_eq!(
            lookup(&q(s, "nope.example.org", RecordType::A)).await,
            Err(DnsError::NoSuchName("nope.example.org".to_owned()))
        );
        assert_eq!(
            lookup(&q(s, "www.example.org", RecordType::MX)).await,
            Err(DnsError::NoRecords {
                name: "www.example.org".to_owned(),
                rtype: "MX".to_owned()
            })
        );
        Ok(())
    }

    #[tokio::test]
    async fn silent_server_times_out() -> Result<(), Box<dyn std::error::Error>> {
        // Bound, never answers.
        let quiet = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
        let addr = quiet.local_addr()?;
        let mut query = q(addr, "www.example.org", RecordType::A);
        query.timeout = Duration::from_millis(400);
        let r = lookup(&query).await;
        assert!(
            matches!(r, Err(DnsError::Timeout(_) | DnsError::Failed(_))),
            "{r:?}"
        );
        drop(quiet);
        Ok(())
    }

    #[tokio::test]
    async fn serials_per_name_server() -> Result<(), Box<dyn std::error::Error>> {
        // Two name servers on the same port: 127.0.0.1 is current,
        // 127.0.0.2 is behind.
        let first = testing::serve(
            "127.0.0.1:0".parse()?,
            2026121902,
            [Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(127, 0, 0, 2)],
        )
        .await?;
        testing::serve(
            SocketAddr::new(Ipv4Addr::new(127, 0, 0, 2).into(), first.port()),
            2026121801,
            [Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(127, 0, 0, 2)],
        )
        .await?;
        let got = serials(&q(first, "example.org", RecordType::SOA), first.port()).await?;
        assert_eq!(
            got,
            vec![
                ServerSerial {
                    server: "ns1.example.org".to_owned(),
                    serial: Ok(2026121902)
                },
                ServerSerial {
                    server: "ns2.example.org".to_owned(),
                    serial: Ok(2026121801)
                },
            ]
        );
        Ok(())
    }
}
