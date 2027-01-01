//! Agents on servers: how they are let in (phase 5, B1). An agent proves who
//! it is with its key; an install token or a person says that it is trusted.
//! What agents send comes through [`intake`], what people do through
//! [`Agents`]. Developer notes: `v2/docs/dev/agent.md`.

pub mod calls;
pub mod checks;
pub mod files;
pub mod install;
pub mod intake;
pub mod jobs;
pub mod logs;
pub(crate) mod machine;
pub mod own;
pub mod programs;
pub mod reach;
pub mod reports;
pub mod silence;
pub mod tokens;
pub mod updates;

use sentinel_core::agent::frame::KeyPair;
use sentinel_store::agents::{self as store, Agent, Standing};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::{Store, StoreError, hosts};
use serde_json::{Value, json};
use sqlx::PgConnection;
use zeroize::Zeroizing;

use crate::access::Access;
use crate::hosts::{CheckMode, HostError, HostInput, Hosts};
use crate::secrets::{KeyRing, SecretsError};
use crate::services::{ServiceError, Services};

/// Why something about agents was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    #[error("The agent was not found.")]
    NotFound,
    #[error("The install token was not found.")]
    TokenNotFound,
    /// It is not in the state for this.
    #[error("{0}")]
    NotNow(&'static str),
    #[error(transparent)]
    Host(#[from] HostError),
    #[error(transparent)]
    Service(#[from] ServiceError),
    #[error(transparent)]
    Secrets(#[from] SecretsError),
    #[error("Could not make a random key.")]
    Random(#[from] getrandom::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for AgentError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

const SERVER_KEY: &str = "agent server key";

/// The key pair that the server signs its answers with; made at first use.
pub async fn server_key(conn: &mut PgConnection, keys: &KeyRing) -> Result<KeyPair, AgentError> {
    if store::server_key(conn).await?.is_none() {
        let new = KeyPair::generate()?;
        let sealed = keys.seal(SERVER_KEY, new.secret().as_slice())?;
        // Someone else may have been first: read what is there.
        store::add_server_key(conn, &new.public().0, &sealed).await?;
    }
    let sealed = store::server_key(conn).await?.ok_or(AgentError::NotFound)?;
    let secret = keys.open(SERVER_KEY, &sealed)?;
    let secret: Zeroizing<[u8; 32]> = Zeroizing::new(
        secret
            .as_slice()
            .try_into()
            .map_err(|_| SecretsError::Open(SERVER_KEY))?,
    );
    Ok(KeyPair::from_secret(&secret))
}

/// The host of an agent that a person lets in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// One that is there. An agent it already has is replaced.
    Host(i64),
    /// A new one, in this folder, with this name or the machine's own.
    New { folder: i64, name: Option<String> },
}

/// What people do with agents.
#[derive(Debug, Clone)]
pub struct Agents {
    store: Store,
}

impl Agents {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Lets in an agent that waits. Returns its host.
    pub async fn approve(
        &self,
        access: &Access,
        id: i64,
        place: &Place,
        (actor, origin): (&Actor, &Origin),
    ) -> Result<i64, AgentError> {
        let mut tx = self.store.pool().begin().await?;
        let agent = store::get(&mut tx, id).await?.ok_or(AgentError::NotFound)?;
        if agent.state != "waiting" {
            return Err(AgentError::NotNow("This agent does not wait for approval."));
        }
        let host = match place {
            Place::Host(host) => {
                hosts::get(&mut tx, *host, true)
                    .await?
                    .filter(|h| access.scope.sees_folder(h.folder_id))
                    .ok_or(HostError::NotFound)?;
                *host
            }
            Place::New { folder, name } => {
                let name = name.as_deref().unwrap_or(&agent.hostname);
                new_host(&self.store, &mut tx, access, (*folder, name), (actor, origin)).await?
            }
        };
        let replaced = store::of_host(&mut tx, host).await?;
        if let Some(old) = replaced {
            store::decide(&mut tx, old, &stands("revoked", "replaced", Some(host))).await?;
        }
        store::decide(&mut tx, id, &stands("trusted", "", Some(host))).await?;
        Services::add_agent_reports(&mut tx, host, actor, origin).await?;
        let detail = json!({
            "hosts": [host], "replaced": replaced, "waited_because": agent.reason, "address": address(&agent),
        });
        log(&mut tx, (actor, origin), "agent.approve", &agent, detail).await?;
        tx.commit().await?;
        // The agent says its own address when it asks again.
        reach::try_ping(&self.store, host, None);
        Ok(host)
    }

    /// Takes away an agent's trust, or turns away one that waits. What it
    /// sends next is refused. Its checks go, and the host is pinged from now
    /// on if it answers. Returns the host that has no agent any more.
    pub async fn revoke(&self, id: i64, who: (&Actor, &Origin)) -> Result<Option<i64>, AgentError> {
        let mut tx = self.store.pool().begin().await?;
        let agent = store::get(&mut tx, id).await?.ok_or(AgentError::NotFound)?;
        if agent.state == "revoked" {
            return Err(AgentError::NotNow("This agent is revoked already."));
        }
        store::decide(&mut tx, id, &stands("revoked", "by_person", agent.host_id)).await?;
        // One that was a copy may have another beside it, which stays.
        let host = match agent.host_id {
            Some(host) if store::of_host(&mut tx, host).await?.is_none() => Some(host),
            _ => None,
        };
        if let Some(host) = host {
            Services::remove_agent_checks(&mut tx, host, who.0, who.1).await?;
        }
        let detail = json!({ "was": agent.state, "address": address(&agent) });
        log(&mut tx, who, "agent.revoke", &agent, detail).await?;
        tx.commit().await?;
        if let Some(host) = host {
            reach::without_agent(&self.store, host, who).await?;
        }
        Ok(host)
    }

    /// Has a trusted agent make a new key. It then waits for approval.
    pub async fn ask_new_key(&self, id: i64, who: (&Actor, &Origin)) -> Result<(), AgentError> {
        let mut tx = self.store.pool().begin().await?;
        let agent = store::get(&mut tx, id).await?.ok_or(AgentError::NotFound)?;
        if agent.state != "trusted" {
            return Err(AgentError::NotNow(
                "Only a trusted agent can be asked for a new key.",
            ));
        }
        store::decide(&mut tx, id, &stands("renew", "asked", agent.host_id)).await?;
        log(&mut tx, who, "agent.new_key", &agent, json!({})).await?;
        tx.commit().await?;
        Ok(())
    }
}

fn stands<'a>(state: &'a str, reason: &'a str, host_id: Option<i64>) -> Standing<'a> {
    Standing {
        state,
        reason,
        host_id,
        matched: None,
    }
}

fn address(agent: &Agent) -> Option<String> {
    agent.address.map(|a| a.addr().to_string())
}

/// A host for a server that has none yet; its agent says whether it is up.
async fn new_host(
    store: &Store,
    tx: &mut PgConnection,
    access: &Access,
    (folder, name): (i64, &str),
    (actor, origin): (&Actor, &Origin),
) -> Result<i64, HostError> {
    let input = HostInput {
        name: name.to_owned(),
        check_mode: CheckMode::Agent,
        ..HostInput::default()
    };
    let host = Hosts::new(store.clone())
        .create_in(tx, access, folder, &input, actor, origin)
        .await?;
    Ok(host.id)
}

async fn log(
    conn: &mut PgConnection,
    (actor, origin): (&Actor, &Origin),
    action: &str,
    agent: &Agent,
    mut detail: Value,
) -> Result<(), StoreError> {
    detail["name"] = json!(agent.hostname);
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("agent", &agent.id.to_string())),
        detail,
    };
    audit::audit(conn, actor, origin, &event).await?;
    Ok(())
}
