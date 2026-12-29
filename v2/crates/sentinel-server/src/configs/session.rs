//! Signs in to a host's device with what is meant for it, for a copy of its
//! configuration or for a ping from there. One session at a time per device:
//! switches have few places for them.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use sentinel_ssh::reach::{Heard, Reach, Way};
use sentinel_ssh::{Answer, Limits, SshError, reach, read_config};
use sentinel_store::{Store, StoreError, credentials as saved, hosts};
use zeroize::Zeroizing;

use crate::own_credentials;

use super::plan::{self, Plan, Plans};
use crate::credentials::ssh_login_of;
use crate::secrets::KeyRing;
use crate::ssh::{Before, PORT, note};

/// Whose sign-in it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum With {
    /// The shared ones that are meant for the host, the one that worked last
    /// (if any) first.
    Shared(Option<i64>),
    /// This one of a person's own, and no other.
    Own(i64),
}

impl With {
    /// The person's own.
    pub fn own(self) -> Option<i64> {
        match self {
            Self::Own(id) => Some(id),
            Self::Shared(_) => None,
        }
    }
}

/// Why there is no use in a sign-in.
pub const NO_SYSTEM: &str = "Sentinel does not know what this device runs.";

/// What to do there.
pub enum Task<'a> {
    /// Reads its configuration; the text is put in here.
    Config(Zeroizing<String>),
    /// Asks another address.
    Reach {
        /// How.
        what: Reach,
        /// From where to where.
        way: Way,
        /// Gets what comes, while it comes.
        heard: &'a mut (dyn FnMut(Heard) + Send),
    },
}

type Lock = tokio::sync::Mutex<()>;

/// The devices with a session, or with somebody who waits for one.
static SESSIONS: LazyLock<Mutex<HashMap<i64, Weak<Lock>>>> = LazyLock::new(Mutex::default);

fn lock_of(host: i64) -> Arc<Lock> {
    let mut all = SESSIONS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(lock) = all.get(&host).and_then(Weak::upgrade) {
        return lock;
    }
    all.retain(|_, l| l.strong_count() > 0);
    let lock = Arc::new(Lock::default());
    all.insert(host, Arc::downgrade(&lock));
    lock
}

/// Where a host answers.
pub(crate) async fn address(
    store_: &Store,
    plans: &Plans,
    host: i64,
) -> Result<Result<SocketAddr, String>, StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let to = hosts::get(&mut conn, host, false).await?;
    drop(conn);
    let to = to.and_then(|h| h.address.map(|a| a.addr().to_string()).or(h.dns_name));
    let Some(to) = to else {
        return Ok(Err("The host has no address or DNS name.".to_owned()));
    };
    let port = plans.eval.value(host, PORT).and_then(|v| v.as_u64());
    let port = port.and_then(|p| u16::try_from(p).ok()).unwrap_or(22);
    let found = sentinel_probes::resolve(&to, Duration::from_secs(5)).await;
    Ok(found
        .map(|ip| SocketAddr::new(ip, port))
        .map_err(|e| format!("{e}.")))
}

/// Does a task on a device: tries its sign-ins until one works. Answers with
/// the shared credential that did (none for a person's own), or why not.
pub async fn signed_in(
    store_: &Store,
    keys: &Arc<KeyRing>,
    plans: &Plans,
    host: i64,
    plan: &Plan,
    with: With,
    task: &mut Task<'_>,
) -> Result<Result<Option<i64>, String>, StoreError> {
    let Some(system) = plan.system else {
        return Ok(Err(NO_SYSTEM.to_owned()));
    };
    let to = match address(store_, plans, host).await? {
        Ok(to) => to,
        Err(why) => return Ok(Err(why)),
    };
    let lock = lock_of(host);
    let _session = lock.lock().await;
    let mut conn = store_.pool().acquire().await?;
    let mut before = Before::load(&mut conn, &plans.eval, host).await?;
    let logins: Vec<(i64, Result<sentinel_ssh::Login, String>)> = match with {
        With::Shared(last) => plan::sealed(&mut conn, plan, last)
            .await?
            .iter()
            .map(|c| (c.id, ssh_login_of(keys, c).map_err(|e| e.to_string())))
            .collect(),
        With::Own(id) => match own_credentials::ready(&mut conn, keys, id, host).await? {
            Ok((login, key)) => {
                before = before.must_be(key);
                vec![(id, Ok(login))]
            }
            Err(why) => return Ok(Err(why)),
        },
    };
    let own = matches!(with, With::Own(_));
    drop(conn);
    let mut why = "No SSH credential is meant for this device.".to_owned();
    for (id, login) in logins {
        let login = match login {
            Ok(login) => login,
            Err(e) => {
                why = e;
                continue;
            }
        };
        let device = before.device(to, Limits::default());
        let answer = match task {
            Task::Config(text) => {
                let answer = read_config(&device, &login, system).await;
                Answer {
                    key: answer.key,
                    got: answer.got.map(|sent| *text = Zeroizing::new(sent)),
                }
            }
            Task::Reach { what, way, heard } => {
                reach(&device, &login, system, *what, *way, &mut **heard).await
            }
        };
        let mut conn = store_.pool().acquire().await?;
        note(&mut conn, host, &answer).await?;
        if own {
            let error = answer.got.as_ref().err().map(ToString::to_string);
            own_credentials::used(&mut conn, id, host, error.as_deref()).await?;
        }
        let e = match answer.got {
            Ok(()) if own => return Ok(Ok(None)),
            Ok(()) => {
                saved::worked(&mut conn, id, host).await?;
                return Ok(Ok(Some(id)));
            }
            Err(e) => e,
        };
        why = e.to_string();
        if own {
            break;
        }
        // Another sign-in may do better only where this one was the trouble.
        // That also keeps passwords from a stranger.
        let its_own = matches!(
            e,
            SshError::Refused(_)
                | SshError::WrongKind(_)
                | SshError::BadKey(_)
                | SshError::Enable(_)
                | SshError::NotAllowed(_)
        );
        if !its_own {
            break;
        }
        saved::failed(&mut conn, id, host, &why).await?;
    }
    Ok(Err(why))
}
