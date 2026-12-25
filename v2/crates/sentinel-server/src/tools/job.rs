//! What was asked for, checked: a tool and how it runs.

use std::collections::BTreeSet;
use std::time::Duration;

use sentinel_probes::trace::Packets;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The ports of `common`: those that say what a device is and does.
pub const COMMON: &[u16] = &[
    21, 22, 23, 25, 53, 80, 88, 110, 111, 135, 139, 143, 179, 389, 443, 445, 465, 515, 554, 587, 631, 636,
    873, 902, 993, 995, 1433, 1521, 1723, 2049, 3000, 3128, 3306, 3389, 5000, 5060, 5061, 5432, 5900, 5985,
    5986, 6379, 8000, 8006, 8080, 8443, 9000, 9090, 9100, 9200, 9443, 10_050, 27_017,
];
/// Most ports in one run.
const MOST_PORTS: usize = 1024;
/// Longest that the pings or rounds of one run may be apart in all.
const LONGEST: Duration = Duration::from_secs(120);

/// A tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    /// Ping.
    Ping,
    /// The steps to a target, asked again and again.
    Mtr,
    /// The steps to a target, once.
    Traceroute,
    /// DNS lookup.
    Dns,
    /// TCP ports.
    Ports,
    /// The certificate of a TLS server.
    Certificate,
}

impl Tool {
    /// As it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ping => "ping",
            Self::Mtr => "mtr",
            Self::Traceroute => "traceroute",
            Self::Dns => "dns",
            Self::Ports => "ports",
            Self::Certificate => "certificate",
        }
    }

    /// It opens connections to services, so the target must be a host or on
    /// the list in Settings.
    pub fn connects(self) -> bool {
        matches!(self, Self::Ports | Self::Certificate)
    }

    /// For the audit log.
    pub fn action(self) -> &'static str {
        match self {
            Self::Ping => "tools.ping",
            Self::Mtr => "tools.mtr",
            Self::Traceroute => "tools.traceroute",
            Self::Dns => "tools.dns",
            Self::Ports => "tools.ports",
            Self::Certificate => "tools.certificate",
        }
    }
}

/// What a path is found with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum With {
    /// Pings.
    #[default]
    Icmp,
    /// UDP to high ports.
    Udp,
}

impl From<With> for Packets {
    fn from(w: With) -> Self {
        match w {
            With::Icmp => Self::Icmp,
            With::Udp => Self::Udp,
        }
    }
}

/// How a tool runs. What a tool does not use is ignored, and what is left
/// out has a default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// Pings (10), or rounds of MTR (20): 1 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u16>,
    /// Milliseconds from one to the next: 200 to 5,000 (1,000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<u16>,
    /// Bytes in a ping: 0 to 1,472 (56).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u16>,
    /// What a path is found with (`icmp`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<With>,
    /// DNS record type (`A`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    /// DNS server to ask; the server's own when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Ports, such as `22, 80, 8000-8010`, or `common`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,
    /// Port of the certificate check (443).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// A checked job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Ping.
    Ping {
        /// How many.
        count: u16,
        /// From one to the next.
        every: Duration,
        /// Bytes.
        size: usize,
    },
    /// Traceroute, or MTR with rounds.
    Path {
        /// What with.
        with: With,
        /// Rounds; `None` for a traceroute.
        rounds: Option<u16>,
        /// From one to the next.
        every: Duration,
    },
    /// DNS lookup.
    Dns {
        /// Record type.
        record: String,
    },
    /// Ports.
    Ports(Vec<u16>),
    /// Certificate on a port.
    Certificate(u16),
}

/// The field that is wrong, and why.
pub type Wrong = (&'static str, String);

fn within(
    field: &'static str,
    value: Option<u16>,
    default: u16,
    least: u16,
    most: u16,
) -> Result<u16, Wrong> {
    let v = value.unwrap_or(default);
    if (least..=most).contains(&v) {
        Ok(v)
    } else {
        Err((field, format!("Enter a number from {least} to {most}.")))
    }
}

/// Checks how a tool shall run; returns the job, and the options as they are
/// kept.
///
/// # Errors
/// The option that is wrong.
pub fn job(tool: Tool, o: &Options) -> Result<(Job, Options), Wrong> {
    let mut kept = Options::default();
    let mut times = |default: u16| -> Result<(u16, Duration), Wrong> {
        let count = within("count", o.count, default, 1, 100)?;
        let every_ms = within("every_ms", o.every_ms, 1000, 200, 5000)?;
        let every = Duration::from_millis(every_ms.into());
        if every * u32::from(count) > LONGEST {
            return Err((
                "count",
                "That takes more than 2 minutes. Choose fewer, or less time between them.".to_owned(),
            ));
        }
        (kept.count, kept.every_ms) = (Some(count), Some(every_ms));
        Ok((count, every))
    };
    let with = o.with.unwrap_or_default();
    let job = match tool {
        Tool::Ping => {
            let (count, every) = times(10)?;
            let size = within("size", o.size, 56, 0, 1472)?;
            kept.size = Some(size);
            Job::Ping {
                count,
                every,
                size: size.into(),
            }
        }
        Tool::Mtr => {
            let (count, every) = times(20)?;
            kept.with = Some(with);
            Job::Path {
                with,
                rounds: Some(count),
                every,
            }
        }
        Tool::Traceroute => {
            kept.with = Some(with);
            Job::Path {
                with,
                rounds: None,
                every: Duration::ZERO,
            }
        }
        Tool::Dns => {
            let record = o.record.as_deref().unwrap_or("A").trim().to_ascii_uppercase();
            if !sentinel_probes::dns::TYPES.contains(&record.as_str()) {
                return Err((
                    "record",
                    format!("Choose one of {}.", sentinel_probes::dns::TYPES.join(", ")),
                ));
            }
            kept.record = Some(record.clone());
            kept.server = o
                .server
                .as_deref()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());
            Job::Dns { record }
        }
        Tool::Ports => {
            let text = o.ports.as_deref().unwrap_or_default().trim();
            let text = if text.is_empty() { "common" } else { text };
            let list = ports(text).map_err(|e| ("ports", e))?;
            kept.ports = Some(text.to_lowercase());
            Job::Ports(list)
        }
        Tool::Certificate => {
            let port = within("port", o.port, 443, 1, u16::MAX)?;
            kept.port = Some(port);
            Job::Certificate(port)
        }
    };
    Ok((job, kept))
}

/// `22, 80, 8000-8010`, or `common`.
fn ports(text: &str) -> Result<Vec<u16>, String> {
    if text.eq_ignore_ascii_case("common") {
        return Ok(COMMON.to_vec());
    }
    if text.len() > 1000 {
        return Err("That list is too long.".to_owned());
    }
    let mut out = BTreeSet::new();
    let number = |t: &str| t.trim().parse::<u16>().ok().filter(|p| *p > 0);
    for part in text.split([',', ' ', ';']).filter(|p| !p.is_empty()) {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (Some(from), Some(to)) = (number(from), number(to)) else {
            return Err(format!(
                "{part} is not a port. Write them like 22, 80, 8000-8010."
            ));
        };
        if from > to || usize::from(to - from) >= MOST_PORTS {
            return Err(format!("{part}: a range goes up, by at most {MOST_PORTS} ports."));
        }
        out.extend(from..=to);
    }
    if out.is_empty() || out.len() > MOST_PORTS {
        return Err(format!("Enter 1 to {MOST_PORTS} ports."));
    }
    Ok(out.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_lists() {
        assert_eq!(ports("80, 22 8000-8002;22"), Ok(vec![22, 80, 8000, 8001, 8002]));
        assert_eq!(ports("Common").map(|p| p.len()), Ok(COMMON.len()));
        assert!(COMMON.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(ports("1-1024").map(|p| p.len()), Ok(1024));
        for bad in [
            "0",
            "x",
            "80-",
            "90-80",
            "1-2000",
            "1-1000 2000-2100",
            ",",
            "65536",
        ] {
            assert!(ports(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn defaults_are_filled_in_and_the_rest_is_dropped() {
        let given = Options {
            size: Some(100),
            port: Some(8443),
            server: Some(" ".to_owned()),
            ..Options::default()
        };
        let (job_, kept) = job(Tool::Ping, &given).expect("a ping");
        assert_eq!(
            job_,
            Job::Ping {
                count: 10,
                every: Duration::from_secs(1),
                size: 100
            }
        );
        assert_eq!((kept.count, kept.port), (Some(10), None));
        assert_eq!(
            job(Tool::Certificate, &given).map(|j| j.0),
            Ok(Job::Certificate(8443))
        );
        let (_, kept) = job(Tool::Dns, &given).expect("a lookup");
        assert_eq!((kept.record.as_deref(), kept.server), (Some("A"), None));
    }

    #[test]
    fn limits() {
        let wrong = |tool, o: Options| job(tool, &o).map_err(|e| e.0).expect_err("refused");
        let count = |count, every_ms| Options {
            count: Some(count),
            every_ms: Some(every_ms),
            ..Options::default()
        };
        assert_eq!(wrong(Tool::Ping, count(101, 1000)), "count");
        assert_eq!(wrong(Tool::Ping, count(100, 5000)), "count");
        assert_eq!(wrong(Tool::Mtr, count(5, 100)), "every_ms");
        let dns = Options {
            record: Some("ANY".to_owned()),
            ..Options::default()
        };
        assert_eq!(wrong(Tool::Dns, dns), "record");
    }
}
