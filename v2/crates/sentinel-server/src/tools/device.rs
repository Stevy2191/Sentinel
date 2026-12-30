//! Ping and traceroute that a switch or a firewall runs (phase 4, F4): the
//! same tools, seen from another place.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use sentinel_ssh::reach::{Heard, Reach, Way};
use sentinel_store::{Store, StoreError, device_configs};

use super::found::{Found, PathStep, PingAnswer};
use super::job::Job;
use super::run::{Shared, Whom, change, name};
use crate::configs::plan::Plans;
use crate::configs::session::{Task, With, signed_in};
use crate::secrets::KeyRing;

/// Most pings from a device: each is a command of its own.
pub const MOST_PINGS: u16 = 30;

/// Longest text of a device that is kept (characters).
const MOST_SAID: usize = 20_000;

/// The device that asks.
#[derive(Debug, Clone)]
pub struct Through {
    /// The database.
    pub store: Store,
    /// Opens the sign-in.
    pub keys: Arc<KeyRing>,
    /// Its host.
    pub host: i64,
    /// Which of its addresses to ask from; it chooses without.
    pub from: Option<Ipv4Addr>,
    /// The credential of the person's own to sign in with, instead of the
    /// shared ones.
    pub own: Option<i64>,
}

impl Through {
    /// Runs a ping or a traceroute.
    ///
    /// # Errors
    /// Why nothing could be found, in words for people.
    pub async fn run(self, job: Job, whom: Whom, found: Shared) -> Result<(), String> {
        let what = match job {
            Job::Ping { count, every, .. } => Reach::Ping { count, every },
            Job::Path { rounds: None, .. } => Reach::Trace,
            _ => return Err("A device can only ping and trace.".to_owned()),
        };
        let Some(IpAddr::V4(to)) = whom.address else {
            return Err("A device can only ask IPv4 addresses.".to_owned());
        };
        let (plans, last) = self.plans().await.map_err(|e| {
            tracing::error!(error = %e, "looking up how to sign in failed");
            "Sentinel could not look up how to sign in.".to_owned()
        })?;
        let plan = plans.of(self.host);
        let with = self.own.map_or(With::Shared(last), With::Own);
        let shown = Arc::clone(&found);
        let mut heard = move |h| change(&shown, |f| add(f, to, h));
        let mut task = Task::Reach {
            what,
            way: Way { to, from: self.from },
            heard: &mut heard,
        };
        signed_in(&self.store, &self.keys, &plans, self.host, &plan, with, &mut task)
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "a tool on a device failed");
                "Sentinel could not write down what the device said.".to_owned()
            })??;
        let addresses = match &*found.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Found::Path { steps, .. } => steps
                .iter()
                .flat_map(|s| &s.addresses)
                .filter_map(|a| a.parse().ok())
                .collect(),
            _ => Vec::new(),
        };
        name(addresses, &found).await;
        Ok(())
    }

    async fn plans(&self) -> Result<(Plans, Option<i64>), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let plans = Plans::load(&mut conn).await?;
        let rows = device_configs::copies(&mut conn, Some(&[self.host])).await?;
        Ok((plans, rows.first().and_then(|r| r.credential_id)))
    }
}

/// Adds what came to what is shown.
fn add(found: &mut Found, target: Ipv4Addr, heard: Heard) {
    match (found, heard) {
        (Found::Ping { answers, .. }, Heard::Ping(ms)) => {
            let n = u16::try_from(answers.len()).unwrap_or(u16::MAX).saturating_add(1);
            answers.push(PingAnswer { n, ms });
        }
        (Found::Path { steps, reached, .. }, Heard::Steps(now)) => {
            *reached = now.iter().any(|s| s.addresses.contains(&target));
            *steps = now
                .into_iter()
                .map(|s| PathStep {
                    number: s.number,
                    addresses: s.addresses.iter().map(ToString::to_string).collect(),
                    times_ms: s.times_ms,
                })
                .collect();
        }
        (Found::Ping { said, .. } | Found::Path { said, .. }, Heard::Said(lines)) => {
            *said = lines.join("\n").chars().take(MOST_SAID).collect();
        }
        _ => {}
    }
}
