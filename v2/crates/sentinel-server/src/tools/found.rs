//! What a tool found, as it is shown and kept.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// An answer to a ping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PingAnswer {
    /// 1 for the first.
    pub n: u16,
    /// Round trip (ms); null when nothing came back.
    pub ms: Option<f64>,
}

/// A step of a path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PathStep {
    /// 1 for the first router.
    pub number: u8,
    /// Who answered, the latest first; more than one when the path changes.
    pub addresses: Vec<String>,
    /// Round trip of each packet (ms); null for those without an answer.
    pub times_ms: Vec<Option<f64>>,
}

/// A port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PortFound {
    /// Number.
    pub port: u16,
    /// `open`; `closed`: refused; `silent`: no answer, as with a firewall.
    pub state: String,
    /// Time to connect (ms).
    pub ms: Option<f64>,
}

/// What a tool found, so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Found {
    /// Ping.
    Ping {
        /// How many are sent in all.
        asked: u16,
        /// Those that have come to an end.
        answers: Vec<PingAnswer>,
        /// What a device was told and answered, word for word.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
    },
    /// Traceroute and MTR.
    Path {
        /// The target itself answered.
        reached: bool,
        /// Rounds so far (MTR); 0 for a traceroute.
        rounds: u16,
        /// Rounds in all.
        asked: u16,
        /// The steps.
        steps: Vec<PathStep>,
        /// DNS names of the addresses.
        names: BTreeMap<String, String>,
        /// What a device was told and answered, word for word.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
    },
    /// DNS lookup.
    Dns {
        /// The name that was asked for (the reverse name for PTR).
        name: String,
        /// The answers.
        answers: Vec<String>,
        /// Time to the answer (ms).
        ms: Option<f64>,
    },
    /// Port check.
    Ports {
        /// How many are asked in all.
        asked: u16,
        /// Those that are known.
        ports: Vec<PortFound>,
    },
    /// Certificate check; empty until there is one.
    Certificate {
        /// The certificate.
        certificate: Option<CertificateFound>,
    },
}

/// A certificate, and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct CertificateFound {
    /// The name it was checked for.
    pub name: String,
    /// Why it is not trusted; null when it is.
    pub problem: Option<String>,
    /// `TLS 1.3`.
    pub protocol: String,
    /// Connecting and handshake (ms).
    pub ms: u64,
    /// Whom it is for.
    pub subject: String,
    /// Who signed it.
    pub issuer: String,
    /// The names it is good for.
    pub names: Vec<String>,
    /// Unix seconds.
    pub not_before: i64,
    /// Unix seconds.
    pub not_after: i64,
    /// `EC 256`.
    pub key: String,
    /// Signature algorithm.
    pub signature: String,
    /// What is weak about it.
    pub weak: Vec<String>,
    /// How many certificates the server sent.
    pub sent: usize,
}

fn ms(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.1} ms")
    } else {
        format!("{v:.0} ms")
    }
}

fn average(all: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = all.fold((0.0, 0_u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

impl Found {
    /// In a few words, for the history.
    pub fn summary(&self) -> String {
        match self {
            Self::Ping { answers, .. } => {
                let back = answers.iter().filter_map(|a| a.ms);
                let n = back.clone().count();
                let time = average(back).map(|a| format!(", {}", ms(a))).unwrap_or_default();
                format!("{n} of {} answered{time}", answers.len())
            }
            Self::Path { reached, steps, .. } if *reached => {
                let time = steps
                    .last()
                    .and_then(|s| average(s.times_ms.iter().copied().flatten()))
                    .map(|a| format!(", {}", ms(a)))
                    .unwrap_or_default();
                match steps.len() {
                    1 => format!("Reached in 1 step{time}"),
                    n => format!("Reached in {n} steps{time}"),
                }
            }
            Self::Path { steps, .. } => match steps.last() {
                Some(s) => format!("Not reached, the last answer is from step {}", s.number),
                None => "Not reached, no answers".to_owned(),
            },
            Self::Dns { answers, .. } => {
                let more = answers.len().saturating_sub(3);
                let first = answers.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                format!("{first}{more}").chars().take(200).collect()
            }
            Self::Ports { ports, .. } => {
                let open: Vec<String> = ports
                    .iter()
                    .filter(|p| p.state == "open")
                    .map(|p| p.port.to_string())
                    .collect();
                match open.len() {
                    0 => format!("None of {} open", ports.len()),
                    1..=8 => format!("{} of {} open: {}", open.len(), ports.len(), open.join(", ")),
                    n => format!("{n} of {} open", ports.len()),
                }
            }
            Self::Certificate { certificate: None } => String::new(),
            Self::Certificate { certificate: Some(c) } => c
                .problem
                .clone()
                .unwrap_or_else(|| format!("Trusted, {}", c.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_a_few_words() {
        let answers = [Some(1.0), None, Some(2.0)];
        let ping = Found::Ping {
            asked: 10,
            answers: (1..).zip(answers).map(|(n, ms)| PingAnswer { n, ms }).collect(),
            said: String::new(),
        };
        assert_eq!(ping.summary(), "2 of 3 answered, 1.5 ms");
        let path = |reached| Found::Path {
            reached,
            rounds: 1,
            asked: 1,
            steps: vec![PathStep {
                number: 1,
                addresses: vec!["10.20.0.1".to_owned()],
                times_ms: vec![Some(12.4), None],
            }],
            names: BTreeMap::new(),
            said: String::new(),
        };
        assert_eq!(path(true).summary(), "Reached in 1 step, 12 ms");
        assert_eq!(
            path(false).summary(),
            "Not reached, the last answer is from step 1"
        );
        let ports = |open: u16| Found::Ports {
            asked: 20,
            ports: (1..=20)
                .map(|port| PortFound {
                    port,
                    state: if port <= open { "open" } else { "closed" }.to_owned(),
                    ms: None,
                })
                .collect(),
        };
        assert_eq!(ports(0).summary(), "None of 20 open");
        assert_eq!(ports(2).summary(), "2 of 20 open: 1, 2");
        assert_eq!(ports(9).summary(), "9 of 20 open");
        let dns = Found::Dns {
            name: "example.org".to_owned(),
            answers: ["a", "b", "c", "d"].map(str::to_owned).to_vec(),
            ms: Some(3.0),
        };
        assert_eq!(dns.summary(), "a, b, c and 1 more");
    }
}
