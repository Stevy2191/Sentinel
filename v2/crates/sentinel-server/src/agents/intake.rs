//! What an agent's message means for its trust. The caller has checked the
//! signature: the agent has the private half of the key it names.

use std::net::IpAddr;

use sentinel_core::agent::frame::Header;
use sentinel_core::agent::messages::{Answer, Ask, Enroll, Enrolled, Refusal, Settings, Wait};
use sentinel_store::agents::{self as store, About, Agent, Alike, Run, Standing, Token};
use sentinel_store::audit::{Actor, ActorKind, Origin};
use sentinel_store::{Store, StoreError};
use serde_json::json;
use sqlx::PgConnection;

use super::machine::{self, Said};
use super::{AgentError, log, new_host, silence, stands, tokens};
use crate::access::{Access, Permission};
use crate::hosts::HostError;
use crate::services::Services;

/// How long an agent that waits for approval waits before it asks again.
const ASK_AGAIN: u32 = 60;
/// Most agents that wait for a person. More are told to come back later, so
/// that a stranger cannot fill the database.
const MAX_WAITING: i64 = 500;
/// Seconds between reports.
pub(super) const REPORT_SECONDS: u32 = 30;

/// Whether a message of a known agent is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admitted {
    /// The agent is trusted, and the message a new one.
    Yes {
        agent: i64,
        host: i64,
    },
    Waiting,
    Refused(Refusal, Option<u64>),
}

impl Admitted {
    /// The answer to a message that is not taken.
    pub fn answer<T>(self) -> Option<Answer<T>> {
        match self {
            Self::Yes { .. } => None,
            Self::Waiting => Some(Answer::Waiting {
                seconds: ASK_AGAIN,
                reason: None,
            }),
            Self::Refused(reason, last_number) => Some(Answer::Refused { reason, last_number }),
        }
    }
}

/// How an agent works until its first waiting request, which brings what is
/// set for its host.
pub fn settings() -> Settings {
    Settings {
        version: 0,
        report_seconds: REPORT_SECONDS,
        // They come with the first waiting request.
        files: Vec::new(),
        programs: Vec::new(),
        logs: Vec::new(),
    }
}

/// Whether to take a message, and writes down that it came. What it says has
/// to be saved in the same transaction.
pub async fn admit(tx: &mut PgConnection, header: &Header, origin: &Origin) -> Result<Admitted, AgentError> {
    let Some(agent) = store::by_key(tx, &header.sender.0).await? else {
        return Ok(Admitted::Refused(Refusal::NotEnrolled, None));
    };
    admit_known(tx, &agent, header, origin).await
}

async fn admit_known(
    tx: &mut PgConnection,
    agent: &Agent,
    header: &Header,
    origin: &Origin,
) -> Result<Admitted, AgentError> {
    let host = match (agent.state.as_str(), agent.host_id) {
        ("trusted", Some(host)) => host,
        ("waiting", _) => return Ok(Admitted::Waiting),
        ("renew", _) => return Ok(Admitted::Refused(Refusal::NewKey, None)),
        _ => return Ok(Admitted::Refused(Refusal::Revoked, None)),
    };
    match next(&store::runs(tx, agent.id).await?, header) {
        Next::Taken(run) => {
            store::heard(tx, agent.id, &run, origin.ip).await?;
            Ok(Admitted::Yes {
                agent: agent.id,
                host,
            })
        }
        Next::Old(last) => Ok(Admitted::Refused(Refusal::OldNumber, Some(last))),
        Next::Clone => {
            // Neither is believed: nobody knows which of them is the host.
            store::decide(tx, agent.id, &stands("renew", "clone", Some(host))).await?;
            let mut from = store::addresses(tx, agent.id).await?;
            from.extend(origin.ip.map(|ip| ip.to_string()));
            from.sort_unstable();
            from.dedup();
            tracing::warn!(
                agent = agent.id,
                host,
                ?from,
                "two machines have the key of one agent"
            );
            let detail = json!({ "hosts": [host], "addresses": from });
            let actor = Actor::system("agents");
            log(tx, (&actor, origin), "agent.cloned", agent, detail).await?;
            Ok(Admitted::Refused(Refusal::NewKey, None))
        }
    }
}

/// What a message is, going by its run and number.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// A new one: what to remember of its run.
    Taken(Run),
    /// Sent again, by the agent or by someone else; the last one taken.
    Old(u64),
    /// Two machines have one key.
    Clone,
}

/// `runs` is newest first.
fn next(runs: &[Run], header: &Header) -> Next {
    let highest = runs
        .iter()
        .map(|r| r.last_number.max(r.last_wait))
        .max()
        .unwrap_or(0);
    let old = |last: i64| Next::Old(last.cast_unsigned());
    let Ok(number) = i64::try_from(header.number) else {
        return old(highest);
    };
    let waits = header.kind == Wait::KIND;
    let run = header.run.cast_signed();
    let taken = |r: Run| {
        Next::Taken(if waits {
            Run {
                last_wait: number,
                ..r
            }
        } else {
            Run {
                last_number: number,
                ..r
            }
        })
    };
    match runs.iter().position(|r| r.run == run) {
        // Above everything before, so that nothing of a run that was
        // forgotten can come back.
        None if number > highest => taken(Run {
            run,
            last_number: 0,
            last_wait: 0,
            began: header.time,
        }),
        None => old(highest),
        Some(at) => {
            let known = runs[at];
            let last = if waits { known.last_wait } else { known.last_number };
            if number <= last {
                old(last)
            } else if at == 0 {
                taken(known)
            } else if header.time > runs[at - 1].began {
                Next::Clone
            } else {
                // Sent before the agent started again, and slow to arrive.
                old(last)
            }
        }
    }
}

/// A new agent, one that waits, or one that asks once more.
pub async fn enroll(
    store: &Store,
    header: &Header,
    asked: &Enroll,
    origin: &Origin,
) -> Result<Answer<Enrolled>, AgentError> {
    match try_enroll(store, header, asked, origin).await {
        // Two at once for one host or name: the other was first.
        Err(AgentError::Store(e)) if e.unique_violation().is_some() => Ok(Answer::Later { seconds: 5 }),
        Err(AgentError::Host(HostError::NameTaken)) => Ok(Answer::Later { seconds: 5 }),
        other => other,
    }
}

async fn try_enroll(
    store: &Store,
    header: &Header,
    asked: &Enroll,
    origin: &Origin,
) -> Result<Answer<Enrolled>, AgentError> {
    let said = Said::new(&asked.machine);
    let macs = machine::macs(&asked.machine.macs);
    let version = sentinel_probes::tcp::printable(asked.version.as_bytes(), 32);
    let update_failed = asked.update_failed.as_deref().unwrap_or_default();
    let update_failed = sentinel_probes::tcp::printable(update_failed.as_bytes(), 500);
    let about = About {
        version: &version,
        program: asked.program.as_deref().filter(|p| super::updates::is_sha256(p)),
        update_failed: &update_failed,
        hostname: &said.hostname,
        os: said.os,
        os_name: &said.os_name,
        kernel: &said.kernel,
        arch: &said.arch,
        machine_uuid: asked.machine.uuid.as_deref().and_then(machine::uuid),
        macs: &macs,
        address: origin.ip,
        // Another one here means that something in between changed it.
        reach: origin
            .ip
            .filter(|ip| asked.machine.address == Some(*ip) && !ip.is_loopback()),
        own: asked
            .machine
            .address
            .filter(|ip| super::reach::leads_somewhere(*ip)),
    };
    let enrolled = Answer::Ok(Enrolled { settings: settings() });

    let mut tx = store.pool().begin().await?;
    let known = store::by_key(&mut tx, &header.sender.0).await?;
    if let Some(agent) = &known {
        let admitted = admit_known(&mut tx, agent, header, origin).await?;
        if admitted != Admitted::Waiting {
            if matches!(admitted, Admitted::Yes { .. }) {
                store::describe(&mut tx, agent.id, &about).await?;
            }
            tx.commit().await?;
            if let Admitted::Yes { host, .. } = admitted {
                super::reach::try_ping(store, host, asked.machine.address);
            }
            return Ok(admitted.answer().unwrap_or(enrolled));
        }
        store::describe(&mut tx, agent.id, &about).await?;
    }

    let token = match &asked.token {
        Some(text) => store::token_by_hash(&mut tx, &tokens::hash(text)).await?,
        None => None,
    };
    let came = token.as_ref().map(|t| t.id);
    let token = match (&asked.token, &token) {
        (None, _) if asked.copied => Err("copy"),
        (None, _) => Err("no_token"),
        (Some(_), None) => Err("unknown_token"),
        (_, Some(token)) => tokens::refused(token, origin.ip).map_or(Ok(token), Err),
    };
    let found = find_host(&mut tx, &about, asked.machine.address, token).await?;
    let verdict = judge(&mut tx, token, found, &said.hostname).await?;

    let (token, host, replaced) = match verdict {
        Verdict::Trust {
            token,
            host,
            replaces,
        } => (token, host, replaces),
        Verdict::Wait { reason, matched } => {
            // Without a token that works, it does not learn which hosts exist.
            let tell = token.map_or_else(|why| why == reason, |_| true);
            let standing = Standing {
                state: "waiting",
                reason,
                host_id: None,
                matched,
            };
            let id = match &known {
                Some(agent) => {
                    store::decide(&mut tx, agent.id, &standing).await?;
                    agent.id
                }
                None if store::waiting(&mut tx).await? >= MAX_WAITING => {
                    tracing::warn!("too many agents wait for approval; turned one away");
                    return Ok(Answer::Later { seconds: 3_600 });
                }
                None => {
                    let id = store::add(&mut tx, &header.sender.0, &about, &standing).await?;
                    tracing::info!(agent = id, reason, "an agent waits for approval");
                    id
                }
            };
            if let Some(token) = came {
                store::came_with(&mut tx, id, token).await?;
            }
            tx.commit().await?;
            return Ok(Answer::Waiting {
                seconds: ASK_AGAIN,
                reason: tell.then(|| reason.to_owned()),
            });
        }
    };

    let actor = Actor {
        kind: ActorKind::Agent,
        id: None,
        name: said.hostname.clone(),
    };
    let new = host.is_none();
    let host = match host {
        Some(host) => host,
        None => {
            let place = (token.folder_id, said.hostname.as_str());
            new_host(store, &mut tx, &Access::system(), place, (&actor, origin)).await?
        }
    };
    if let Some(old) = replaced {
        store::decide(&mut tx, old, &stands("revoked", "replaced", Some(host))).await?;
    }
    let standing = stands("trusted", "", Some(host));
    let id = match &known {
        Some(agent) => {
            store::decide(&mut tx, agent.id, &standing).await?;
            agent.id
        }
        None => store::add(&mut tx, &header.sender.0, &about, &standing).await?,
    };
    store::came_with(&mut tx, id, token.id).await?;
    store::use_token(&mut tx, token.id).await?;
    if let Next::Taken(run) = next(&[], header) {
        store::heard(&mut tx, id, &run, origin.ip).await?;
    }
    Services::add_agent_reports(&mut tx, host, &actor, origin).await?;
    if let Some(agent) = store::get(&mut tx, id).await? {
        let detail = json!({ "hosts": [host], "new_host": new, "replaced": replaced, "token": token.name });
        log(&mut tx, (&actor, origin), "agent.enroll", &agent, detail).await?;
    }
    tx.commit().await?;
    super::reach::try_ping(store, host, asked.machine.address);
    Ok(enrolled)
}

// ---------------------------------------------------------------------------
// Who is let in

/// The host that a machine seems to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    One(i64, &'static str),
    /// More than one has its UUID, its network cards or its address.
    Several,
    None,
}

/// `own` is the address that the machine says it has. A name and an address are
/// easy to claim, so they only count together while the token's maker may still
/// approve agents: then it is as if they had chosen the host.
async fn find_host(
    tx: &mut PgConnection,
    about: &About<'_>,
    own: Option<IpAddr>,
    token: Result<&Token, &'static str>,
) -> Result<Found, StoreError> {
    let mut by = Vec::new();
    if let Some(uuid) = about.machine_uuid {
        by.push(("uuid", store::hosts_by_uuid(tx, uuid).await?));
    }
    by.push((
        "mac",
        store::hosts_by_mac(tx, about.macs, about.machine_uuid).await?,
    ));
    let own = own.filter(|ip| super::reach::leads_somewhere(*ip));
    let alike = store::hosts_alike(tx, about.hostname, own).await?;
    let mut both: Vec<&Alike> = alike.iter().filter(|h| h.same_name && h.same_address).collect();
    if let (Ok(token), false) = (token, both.is_empty()) {
        let maker = Access::read(tx, token.created_by_id).await?;
        if !maker.can_everywhere(Permission::InventoryEdit) {
            both.clear();
        }
    }
    let ids = |hosts: &[&Alike]| hosts.iter().map(|h| h.id).collect();
    by.push(("name_address", ids(&both)));
    // The best one: a person looks at it anyway.
    let named: Vec<&Alike> = alike.iter().filter(|h| h.same_name).take(1).collect();
    by.push(("name", ids(&named)));
    let placed: Vec<&Alike> = alike.iter().filter(|h| h.same_address).collect();
    by.push(("address", ids(&placed)));
    Ok(by
        .iter()
        .find_map(|(by, hosts)| match hosts.as_slice() {
            [] => None,
            [one] => Some(Found::One(*one, by)),
            _ => Some(Found::Several),
        })
        .unwrap_or(Found::None))
}

enum Verdict<'a> {
    /// In, with this token: as this host, or as a new one. The agent that it
    /// had is silent, and loses its trust.
    Trust {
        token: &'a Token,
        host: Option<i64>,
        replaces: Option<i64>,
    },
    /// A person decides.
    Wait {
        reason: &'static str,
        matched: Option<(i64, &'static str)>,
    },
}

async fn judge<'a>(
    tx: &mut PgConnection,
    token: Result<&'a Token, &'static str>,
    found: Found,
    hostname: &str,
) -> Result<Verdict<'a>, StoreError> {
    let wait = |reason, matched| Ok(Verdict::Wait { reason, matched });
    let (host, by) = match (token.ok().and_then(|t| t.host_id), found) {
        // Made for one host, and used on another.
        (Some(host), Found::One(other, by @ ("uuid" | "mac"))) if other != host => {
            return wait("other_host", Some((other, by)));
        }
        (Some(host), _) => (host, "token"),
        (None, Found::One(host, by)) => (host, by),
        (None, Found::Several) => return wait(token.err().unwrap_or("several_hosts"), None),
        (None, Found::None) => {
            return match token {
                Err(why) => wait(why, None),
                Ok(_) if hostname.is_empty() => wait("no_name", None),
                Ok(token) => Ok(Verdict::Trust {
                    token,
                    host: None,
                    replaces: None,
                }),
            };
        }
    };
    let matched = Some((host, by));
    // Before the token: a copied machine brings a token that is as good.
    if store::is_cloned(tx, host).await? {
        return wait("clone", matched);
    }
    match token {
        Err(why) => wait(why, matched),
        // Two machines can have one name, and at two sites one address; a
        // person has to say.
        Ok(_) if by == "name" => wait("same_name", matched),
        Ok(_) if by == "address" => wait("same_address", matched),
        Ok(token) => {
            let replaces = store::of_host(tx, host).await?;
            // Installed again, it is the same machine with a new key. A name and
            // an address another machine can have too.
            if replaces.is_some()
                && !(matches!(by, "token" | "uuid" | "mac") && silence::gone(tx, host).await?)
            {
                return wait("host_has_agent", matched);
            }
            Ok(Verdict::Trust {
                token,
                host: Some(host),
                replaces,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentinel_core::agent::frame::PublicKey;
    use sentinel_core::agent::messages::Report;

    fn header(kind: u8, run: u64, number: u64, time: i64) -> Header {
        Header {
            protocol: 1,
            kind,
            sender: PublicKey([1; 32]),
            run,
            number,
            time,
        }
    }

    fn report(run: u64, number: u64, time: i64) -> Header {
        header(Report::KIND, run, number, time)
    }

    /// What the server remembers after these messages; all must be taken.
    fn after(messages: &[Header]) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for m in messages {
            let Next::Taken(run) = next(&runs, m) else {
                panic!("not taken: {m:?}");
            };
            match runs.iter_mut().find(|r| r.run == run.run) {
                Some(known) => *known = run,
                None => runs.insert(0, run),
            }
        }
        runs
    }

    #[test]
    fn a_message_is_taken_once() {
        let runs = after(&[report(9, 100, 1_000), report(9, 101, 1_030)]);
        assert_eq!(next(&runs, &report(9, 101, 1_030)), Next::Old(101));
        assert_eq!(next(&runs, &report(9, 100, 1_000)), Next::Old(101));
        assert!(matches!(next(&runs, &report(9, 102, 1_060)), Next::Taken(_)));
        // Too large to count on from.
        assert_eq!(next(&runs, &report(9, u64::MAX, 1_060)), Next::Old(101));
    }

    #[test]
    fn a_waiting_request_counts_apart() {
        let runs = after(&[report(9, 100, 1_000), header(Wait::KIND, 9, 105, 1_000)]);
        assert!(matches!(next(&runs, &report(9, 103, 1_030)), Next::Taken(_)));
        assert_eq!(next(&runs, &header(Wait::KIND, 9, 104, 1_030)), Next::Old(105));
    }

    #[test]
    fn a_restart_goes_on_above_the_last_number() {
        let runs = after(&[report(9, 100, 1_000), header(Wait::KIND, 9, 105, 1_000)]);
        // Or something of a run long forgotten comes back.
        assert_eq!(next(&runs, &report(4, 104, 900)), Next::Old(105));
        let runs = after(&[report(9, 100, 1_000), report(4, 106, 1_100)]);
        assert_eq!((runs[0].run, runs.len()), (4, 2));
    }

    #[test]
    fn two_machines_with_one_key_are_noticed() {
        let runs = after(&[report(9, 100, 1_000), report(4, 106, 1_100)]);
        // Sent again, or late: no reason for alarm.
        assert_eq!(next(&runs, &report(9, 100, 1_000)), Next::Old(100));
        assert_eq!(next(&runs, &report(9, 101, 1_099)), Next::Old(100));
        assert_eq!(next(&runs, &report(9, 107, 1_130)), Next::Clone);
        // A run whose id does not fit a signed number is a run like others.
        let runs = after(&[report(u64::MAX, 1, 0), report(3, 2, 1)]);
        assert_eq!(next(&runs, &report(u64::MAX, 3, 2)), Next::Clone);
    }
}
