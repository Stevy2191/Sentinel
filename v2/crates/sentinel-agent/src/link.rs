//! The way to the server: a signed message there, a signed answer back.

use std::net::IpAddr;
use std::time::Duration;

use sentinel_core::agent::frame::{FrameError, MAX_FRAME, Unverified, open_answer, seal};
use sentinel_core::agent::messages::{Answer, Ask};
use ureq::tls::{RootCerts, TlsConfig};

use crate::identity::Identity;

/// A server or proxy that does not answer in this time does not count.
const PATIENCE: Duration = Duration::from_secs(30);

/// Why there is no answer, in words for whoever reads the log.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("the server cannot be reached: {0}")]
    Unreachable(String),
    #[error("the server, or a proxy before it, answered with error {0}")]
    Status(u16),
    #[error("the answer is not from the server this agent was installed for: {0}")]
    Answer(FrameError),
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
    pub fn new(url: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .tls_config(tls())
            .http_status_as_error(false)
            // The address in the settings is the one to use.
            .max_redirects(0)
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
        let away = |e: ureq::Error| LinkError::Unreachable(e.to_string());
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
