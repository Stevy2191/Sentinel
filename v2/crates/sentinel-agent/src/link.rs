//! The way to the server: a signed message there, a signed answer back.

use std::net::IpAddr;
use std::time::Duration;

use sentinel_core::agent::frame::{FrameError, MAX_FRAME, Unverified, open_answer, seal};
use sentinel_core::agent::messages::{Answer, Ask};
use ureq::tls::{RootCerts, TlsConfig};

use crate::clock;
use crate::identity::Identity;

/// A server or proxy that does not answer in this time does not count.
const PATIENCE: Duration = Duration::from_secs(30);

/// Why there is no answer, in words for whoever reads the log.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("the server cannot be reached: {0}")]
    Unreachable(String),
    #[error("the server, or a proxy before it, answered with {0}")]
    Status(u16),
    #[error("the answer is not from the server this agent was installed for: {0}")]
    Answer(FrameError),
    #[error("what answers at this address is not Sentinel")]
    NotSentinel,
    #[error("the message cannot be made: {0}")]
    Message(FrameError),
}

/// Something that brings bytes to the server and back.
pub trait Carry {
    fn carry(&self, frame: Vec<u8>, patience: Duration) -> Result<Vec<u8>, LinkError>;

    /// This host's address on the way to the server.
    fn own_address(&self) -> Option<IpAddr> {
        None
    }
}

/// Over HTTPS.
#[derive(Debug, Clone)]
pub struct Https {
    agent: ureq::Agent,
    url: String,
}

impl Https {
    pub fn new(url: &str, proxy: Option<&str>) -> Self {
        // Without one in the settings, that of the system.
        let proxy = proxy
            .and_then(|p| ureq::Proxy::new(p).ok())
            .or_else(ureq::Proxy::try_from_env);
        // The address in the settings is the one to use.
        Self::to(url, proxy, 0)
    }

    /// Where the system itself gets its package lists from.
    #[cfg(target_os = "linux")]
    pub fn mirror() -> Self {
        Self::to("", ureq::Proxy::try_from_env(), 5)
    }

    fn to(url: &str, proxy: Option<ureq::Proxy>, redirects: u32) -> Self {
        let agent = ureq::Agent::config_builder()
            .proxy(proxy)
            .tls_config(tls())
            .http_status_as_error(false)
            .max_redirects(redirects)
            .user_agent(concat!("sentinel-agent/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self {
            agent,
            url: url.to_owned(),
        }
    }
}

#[cfg(not(windows))]
fn tls() -> TlsConfig {
    TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(
            std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
        )
        .build()
}

#[cfg(windows)]
fn tls() -> TlsConfig {
    TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

impl Carry for Https {
    fn own_address(&self) -> Option<IpAddr> {
        crate::machine::address_toward(&self.url)
    }

    fn carry(&self, frame: Vec<u8>, patience: Duration) -> Result<Vec<u8>, LinkError> {
        let away = |e: ureq::Error| LinkError::Unreachable(explain(&e));
        let mut answer = self
            .agent
            .post(&self.url)
            .content_type("application/octet-stream")
            .config()
            .timeout_global(Some(patience))
            .build()
            .send(&frame[..])
            .map_err(away)?;
        if answer.status() != 200 {
            return Err(LinkError::Status(answer.status().as_u16()));
        }
        let limit = u64::try_from(MAX_FRAME).unwrap_or(u64::MAX);
        answer
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(away)
    }
}

/// What went wrong on the way, in words for whoever runs this host.
pub fn explain(error: &ureq::Error) -> String {
    use std::io::ErrorKind;
    match error {
        ureq::Error::HostNotFound => "its name is not known here; check the address and DNS".to_owned(),
        ureq::Error::Timeout(_) => "it did not answer in time; a firewall may be in the way".to_owned(),
        ureq::Error::ConnectProxyFailed(why) => format!("the proxy refused: {why}"),
        ureq::Error::Io(e) if certificate(e).is_none() => match e.kind() {
            ErrorKind::ConnectionRefused => "nothing listens at that address and port".to_owned(),
            ErrorKind::TimedOut => "it did not answer in time; a firewall may be in the way".to_owned(),
            ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => {
                "there is no way to its network from here".to_owned()
            }
            _ => e.to_string(),
        },
        other => certificate(other).unwrap_or_else(|| other.to_string()),
    }
}

/// What is wrong with the server's certificate, if that is it.
#[cfg(not(windows))]
fn certificate(error: &(dyn std::error::Error + 'static)) -> Option<String> {
    use rustls::CertificateError as Wrong;
    let mut at = Some(error);
    while let Some(e) = at {
        let found = match e.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::Rustls(e)) => Some(e),
            Some(ureq::Error::Io(e)) => return certificate(e),
            _ => e.downcast_ref::<rustls::Error>(),
        };
        if let Some(rustls::Error::InvalidCertificate(wrong)) = found {
            return Some(match wrong {
                Wrong::UnknownIssuer => {
                    "this host does not know who issued its certificate; if it is your own \
                     certificate authority, add its certificate to those this host trusts"
                        .to_owned()
                }
                Wrong::Expired | Wrong::ExpiredContext { .. } => {
                    "its certificate has expired, or this host's clock is wrong".to_owned()
                }
                Wrong::NotValidYet | Wrong::NotValidYetContext { .. } => {
                    "its certificate is not valid yet; check this host's clock".to_owned()
                }
                Wrong::NotValidForName | Wrong::NotValidForNameContext { .. } => {
                    "its certificate is for another name".to_owned()
                }
                other => format!("its certificate is not good: {other}"),
            });
        }
        if let Some(e) = found {
            return Some(format!("no safe connection: {e}"));
        }
        // An io::Error only shows what is inside it through get_ref.
        at = match e.downcast_ref::<std::io::Error>().and_then(|e| e.get_ref()) {
            Some(inner) => Some(inner),
            None => e.source(),
        };
    }
    None
}

/// Windows says it itself, in its own language.
#[cfg(windows)]
fn certificate(_: &(dyn std::error::Error + 'static)) -> Option<String> {
    None
}

/// What is at the server's address, as seen from this host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub version: String,
    /// How far this host's clock is ahead of the server's, in seconds.
    pub ahead: Option<i64>,
}

impl Https {
    /// Gets a file from the server, up to a size.
    pub fn get(&self, url: &str, most: u64, patience: Duration) -> Result<Vec<u8>, LinkError> {
        let away = |e: ureq::Error| LinkError::Unreachable(explain(&e));
        let request = self.agent.get(url).config().timeout_global(Some(patience));
        let mut answer = request.build().call().map_err(away)?;
        if answer.status() != 200 {
            return Err(LinkError::Status(answer.status().as_u16()));
        }
        let body = answer.body_mut().with_config().limit(most);
        body.read_to_vec().map_err(away)
    }

    /// Looks whether a Sentinel server is there (`GET /health`). For
    /// `sentinel-agent status`; the agent itself does not need it.
    pub fn look(&self, server: &str) -> Result<Seen, LinkError> {
        let away = |e: ureq::Error| LinkError::Unreachable(explain(&e));
        let mut answer = self
            .agent
            .get(format!("{server}/health"))
            .config()
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .call()
            .map_err(away)?;
        if answer.status() != 200 {
            return Err(LinkError::Status(answer.status().as_u16()));
        }
        let ahead = answer
            .headers()
            .get("date")
            .and_then(|d| d.to_str().ok())
            .and_then(clock::from_http)
            .map(|theirs| clock::now() / 1000 - theirs);
        let text = answer
            .body_mut()
            .with_config()
            .limit(10_000)
            .read_to_string()
            .map_err(away)?;
        let health: sentinel_core::Health =
            serde_json::from_str(&text).map_err(|_| LinkError::NotSentinel)?;
        Ok(Seen {
            version: health.version,
            ahead,
        })
    }
}

/// Asks the server something. An answer that it did not sign is no answer.
pub fn ask<A: Ask>(way: &impl Carry, me: &mut Identity, message: &A) -> Result<Answer<A::Reply>, LinkError> {
    ask_for(way, me, message, PATIENCE)
}

/// The same, with another patience.
pub fn ask_for<A: Ask>(
    way: &impl Carry,
    me: &mut Identity,
    message: &A,
    patience: Duration,
) -> Result<Answer<A::Reply>, LinkError> {
    let stamp = me.stamp();
    let frame = seal(&me.key, &me.server, stamp, message).map_err(LinkError::Message)?;
    let asked = *Unverified::parse(&frame).map_err(LinkError::Message)?.claims();
    let answer = way.carry(frame, patience)?;
    open_answer::<A>(&answer, &me.server, &asked)
        .map(|(_, answer)| answer)
        .map_err(LinkError::Answer)
}
