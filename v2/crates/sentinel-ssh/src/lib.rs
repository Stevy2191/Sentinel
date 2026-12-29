//! Signs in to network devices over SSH, reads their configuration, and lets
//! them ping. The only crate that does. It types a few commands that are built in
//! ([`commands`]) and cannot be told to type anything else, so whoever can
//! change settings, profiles or imports still cannot make Sentinel change a
//! device.
//!
//! A device's host key is remembered by the caller and handed back in
//! ([`Device::known`]): when another one shows up, no password is sent.
//! Everything a device says is untrusted: it has a longest size and time,
//! and loses its control characters ([`screen`]).
//!
//! Developer notes: `v2/docs/dev/config-backup.md`.

mod algorithms;
pub mod commands;
mod error;
mod login;
pub mod reach;
mod screen;
mod session;

use std::net::SocketAddr;
use std::time::Duration;

pub use commands::System;
pub use error::SshError;
pub use login::{By, HostKey, Login, public_key};
use reach::{Heard, Reach, Way};
use session::Session;

/// How long a sign-in and a command may take, and how much may come back.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Until the connection stands and the sign-in is done.
    pub sign_in: Duration,
    /// Without a sign of life from the device. A small switch thinks for a
    /// while before it shows its configuration.
    pub silence: Duration,
    /// For everything together.
    pub whole: Duration,
    /// Bytes that may come back.
    pub bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            sign_in: Duration::from_secs(20),
            silence: Duration::from_secs(45),
            whole: Duration::from_secs(300),
            bytes: 16 * 1024 * 1024,
        }
    }
}

/// A device to sign in to.
#[derive(Debug, Clone)]
pub struct Device<'a> {
    /// Where.
    pub to: SocketAddr,
    /// The host key it had before; none at the first sign-in.
    pub known: Option<&'a HostKey>,
    /// Old encryption may be used. Without it such a device is refused.
    pub old_encryption: bool,
    /// How long, how much.
    pub limits: Limits,
}

/// Bytes that a ping, a traceroute or a prompt may take.
const SHORT: usize = 256 * 1024;

impl Device<'_> {
    /// For what has a short answer.
    fn briefly(&self) -> Self {
        let mut device = self.clone();
        device.limits.bytes = device.limits.bytes.min(SHORT);
        device
    }
}

/// What a sign-in came to. The host key is there as soon as the device
/// proved it, also when something failed later.
#[derive(Debug)]
pub struct Answer<T> {
    /// The device's host key.
    pub key: Option<HostKey>,
    /// What was asked for.
    pub got: Result<T, SshError>,
}

/// Reads the configuration that is in force.
pub async fn read_config(device: &Device<'_>, login: &Login, system: System) -> Answer<String> {
    run(device, login, async |s: &mut Session| {
        s.read_config(system, login).await
    })
    .await
}

/// Lets the device ping an address or find the way to it, and hands on what
/// comes while it comes.
pub async fn reach(
    device: &Device<'_>,
    login: &Login,
    system: System,
    what: Reach,
    way: Way,
    mut heard: impl FnMut(Heard) + Send,
) -> Answer<()> {
    run(&device.briefly(), login, async |s: &mut Session| {
        s.reach(login, system, what, way, &mut heard).await
    })
    .await
}

/// Finds out who a device is, and hangs up before any user name or password
/// is sent.
pub async fn identity(device: &Device<'_>) -> Result<HostKey, SshError> {
    tokio::time::timeout(device.limits.sign_in, session::identity(device))
        .await
        .unwrap_or(Err(SshError::Timeout))
}

/// Signs in and out again; answers with the prompt, which has the device's
/// name in it.
pub async fn hello(device: &Device<'_>, login: &Login) -> Answer<String> {
    run(&device.briefly(), login, async |s: &mut Session| {
        Ok(s.prompt().to_owned())
    })
    .await
}

async fn run<T>(
    device: &Device<'_>,
    login: &Login,
    job: impl AsyncFnOnce(&mut Session) -> Result<T, SshError>,
) -> Answer<T> {
    let mut key = None;
    let whole = async {
        let sign_in = Session::open(device, login, &mut key);
        let mut session = match tokio::time::timeout(device.limits.sign_in, sign_in).await {
            Ok(session) => session?,
            Err(_) => return Err(SshError::Timeout),
        };
        let got = job(&mut session).await;
        session.close().await;
        got
    };
    let got = tokio::time::timeout(device.limits.whole, whole)
        .await
        .unwrap_or(Err(SshError::Timeout));
    Answer { key, got }
}
