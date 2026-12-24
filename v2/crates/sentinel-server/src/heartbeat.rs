//! Who watches Sentinel? (phase 2, D12.) A server that is down cannot say
//! so. While all is well, this asks for an address outside every minute; a
//! service there (Healthchecks, Uptime Kuma, another Sentinel) raises the
//! alarm when that stops. It also stops when Sentinel runs but no longer
//! checks or alerts. Developer notes: `v2/docs/dev/self-monitoring.md`;
//! user-facing: `v2/help/who-watches-sentinel.md`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use reqwest::Method;
use reqwest::header::HeaderMap;
use secrecy::ExposeSecret;
use sentinel_notify::Outbound;
use sentinel_notify::outbound::{Call, parse_url};
use serde::Serialize;
use utoipa::ToSchema;

use crate::health::now;
use crate::scheduler::Scheduler;
use crate::settings::{SettingDef, Settings, SettingsError};

/// The address, a secret: whoever knows it can say that all is well.
pub const SETTING: &str = "heartbeat.url";
/// How often.
const EVERY: Duration = Duration::from_secs(60);
/// A part that has not done its work for this long stands still (seconds).
const STILL: i64 = 180;
/// The same for sending alerts: a round can wait for slow mail servers.
const STILL_SENDING: i64 = 900;

static ALERTS_WORKED: AtomicI64 = AtomicI64::new(0);
static ALERTS_SENT: AtomicI64 = AtomicI64::new(0);

/// Who is to be alerted was worked out just now.
pub(crate) fn alerts_worked_out() {
    ALERTS_WORKED.store(now(), Ordering::Relaxed);
}

/// What was due to be sent was tried just now.
pub(crate) fn alerts_sent() {
    ALERTS_SENT.store(now(), Ordering::Relaxed);
}

/// The heartbeat to the outside.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Heartbeat {
    /// `off` (no address is set), `waiting` (for the first one), `ok`,
    /// `failing` (the address does not answer as it should) or `held`
    /// (Sentinel itself is not well, so it keeps quiet on purpose).
    pub state: String,
    /// The last one that arrived (RFC 3339).
    pub last_sent: Option<String>,
    /// Why there is none now.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Last {
    sent: Option<i64>,
    /// `failing` or `held`, and why.
    trouble: Option<(&'static str, String)>,
}

fn last() -> &'static Mutex<Last> {
    static LAST: OnceLock<Mutex<Last>> = OnceLock::new();
    LAST.get_or_init(Mutex::default)
}

fn note(sent: Result<(), (&'static str, String)>) {
    let mut l = last().lock().unwrap_or_else(PoisonError::into_inner);
    match sent {
        Ok(()) => {
            *l = Last {
                sent: Some(now()),
                trouble: None,
            }
        }
        Err(why) => l.trouble = Some(why),
    }
}

/// How the heartbeat is doing.
pub fn status(is_set: bool) -> Heartbeat {
    if !is_set {
        return Heartbeat {
            state: "off".to_owned(),
            ..Heartbeat::default()
        };
    }
    let l = last().lock().unwrap_or_else(PoisonError::into_inner).clone();
    let last_sent = l
        .sent
        .and_then(|s| jiff::Timestamp::from_second(s).ok())
        .map(|t| t.to_string());
    let (state, error) = match l.trouble {
        Some((state, why)) => (state, Some(why)),
        None if l.sent.is_some() => ("ok", None),
        None => ("waiting", None),
    };
    Heartbeat {
        state: state.to_owned(),
        last_sent,
        error,
    }
}

/// Why a heartbeat was not sent.
#[derive(Debug, thiserror::Error)]
pub enum HeartbeatError {
    /// No address is set.
    #[error("No address is set.")]
    Off,
    /// The other side did not take it.
    #[error("{0}")]
    Failed(String),
    /// Reading the address failed.
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// Sends one now, well or not.
pub async fn send(settings: &Settings, out: &Outbound) -> Result<(), HeartbeatError> {
    let def = SettingDef::find(SETTING).ok_or(HeartbeatError::Off)?;
    let address = settings.get_secret(def).await?.ok_or(HeartbeatError::Off)?;
    let failed = |why: String| {
        note(Err(("failing", why.clone())));
        HeartbeatError::Failed(why)
    };
    let url = parse_url("url", address.expose_secret(), false).map_err(|e| failed(e.message))?;
    let call = Call {
        system: "The heartbeat address",
        method: Method::GET,
        url,
        headers: HeaderMap::new(),
        body: None,
        secrets: vec![address.expose_secret()],
    };
    out.call(call).await.map_err(|e| failed(e.message))?;
    note(Ok(()));
    Ok(())
}

/// What the parts did lately.
#[derive(Debug, Clone, Copy)]
struct Signs {
    /// The scheduler looked at its plan since the last heartbeat.
    scheduler: bool,
    /// When the others last did their work (Unix seconds).
    triggers: i64,
    alerts: i64,
    sending: i64,
}

/// What stands still, if anything. Pure.
fn stands_still(s: &Signs, now: i64) -> Option<&'static str> {
    if !s.scheduler {
        return Some("Checks are not being started.");
    }
    if now - s.triggers > STILL {
        return Some("Triggers are not being evaluated.");
    }
    if now - s.alerts > STILL {
        return Some("Nobody works out who to alert.");
    }
    if now - s.sending > STILL_SENDING {
        return Some("Alerts are not being sent.");
    }
    None
}

/// Sends one every minute while all is well.
pub fn spawn(settings: Settings, checks: Scheduler, out: Outbound) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut reloads = checks.stats().reloads;
        // At once: nobody has done anything yet.
        every.tick().await;
        loop {
            every.tick().await;
            let r = checks.stats().reloads;
            let signs = Signs {
                scheduler: r != reloads,
                triggers: crate::health::triggers_last_run(),
                alerts: ALERTS_WORKED.load(Ordering::Relaxed),
                sending: ALERTS_SENT.load(Ordering::Relaxed),
            };
            reloads = r;
            if let Some(why) = stands_still(&signs, now()) {
                tracing::error!(why, "Sentinel is not well, so no heartbeat is sent");
                note(Err(("held", why.to_owned())));
                continue;
            }
            // Reading the address fails without the database: no heartbeat
            // then either.
            match send(&settings, &out).await {
                Ok(()) | Err(HeartbeatError::Off) => {}
                Err(e) => tracing::warn!(error = %e, "sending the heartbeat failed"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_part_that_stands_still_is_enough() {
        let well = Signs {
            scheduler: true,
            triggers: 1_000,
            alerts: 1_000,
            sending: 1_000,
        };
        assert_eq!(stands_still(&well, 1_010), None);
        assert_eq!(stands_still(&well, 1_180), None);
        let ill = |s: Signs| stands_still(&s, 1_181).is_some();
        assert!(ill(well));
        let later = Signs {
            triggers: 1_180,
            alerts: 1_180,
            ..well
        };
        assert!(!ill(later));
        assert!(ill(Signs {
            scheduler: false,
            ..later
        }));
        assert!(ill(Signs { sending: 1, ..later }));
        assert!(ill(Signs { alerts: 1, ..later }));
    }
}
