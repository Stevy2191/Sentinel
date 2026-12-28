//! Install tokens: made by a person, given to an installer. One use and one
//! day unless they say otherwise. Only the SHA-256 is kept.

use std::net::IpAddr;

use ipnet::IpNet;
use sentinel_core::agent::token::{InstallToken, PREFIX};
use sentinel_store::agents::{self as store, NewToken, Token};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::{Store, folders, hosts};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use zeroize::Zeroizing;

use super::{AgentError, server_key};
use crate::access::Access;
use crate::secrets::KeyRing;

/// Most hosts that one token can add.
pub const MAX_USES: i32 = 1_000;
/// Longest lifetime: 90 days.
pub const MAX_HOURS: i32 = 90 * 24;
/// Lifetime when none is given.
pub const DEFAULT_HOURS: i32 = 24;
/// Most networks on one token.
const MAX_NETWORKS: usize = 32;

/// What a person asks for.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub name: String,
    pub folder_id: i64,
    /// Only for this host.
    pub host_id: Option<i64>,
    pub max_uses: i32,
    pub hours: i32,
    /// `10.20.0.0/16`, or one address.
    pub networks: Vec<String>,
}

pub(super) fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.trim().as_bytes()).into()
}

fn network(text: &str) -> Result<IpNet, AgentError> {
    let text = text.trim();
    let net = text
        .parse::<IpNet>()
        .or_else(|_| text.parse::<IpAddr>().map(IpNet::from));
    net.map(|n| n.trunc()).map_err(|_| {
        AgentError::Invalid(
            "networks",
            format!("{text} is not a network. Write it as 10.20.0.0/16, or one address."),
        )
    })
}

fn within(field: &'static str, n: i32, max: i32, what: &str) -> Result<i32, AgentError> {
    if (1..=max).contains(&n) {
        Ok(n)
    } else {
        Err(AgentError::Invalid(field, format!("Choose 1 to {max} {what}.")))
    }
}

/// Makes a token. The text is only here: Sentinel does not keep it.
pub async fn create(
    store: &Store,
    keys: &KeyRing,
    access: &Access,
    wanted: &Wanted,
    (actor, origin): (&Actor, &Origin),
) -> Result<(Zeroizing<String>, Token), AgentError> {
    let name = wanted.name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        let text = "Use 1 to 64 characters for the name, such as \"Servers at HQ\".";
        return Err(AgentError::Invalid("name", text.to_owned()));
    }
    let max_uses = within("max_uses", wanted.max_uses, MAX_USES, "servers")?;
    let hours = within("hours", wanted.hours, MAX_HOURS, "hours")?;
    if wanted.host_id.is_some() && max_uses != 1 {
        let text = "A token for one host works once.";
        return Err(AgentError::Invalid("max_uses", text.to_owned()));
    }
    if wanted.networks.len() > MAX_NETWORKS {
        let text = format!("At most {MAX_NETWORKS} networks.");
        return Err(AgentError::Invalid("networks", text));
    }
    let networks = wanted
        .networks
        .iter()
        .map(|n| network(n))
        .collect::<Result<Vec<_>, _>>()?;

    let mut tx = store.pool().begin().await?;
    let sees = |folder| access.scope.sees_folder(folder);
    if !sees(wanted.folder_id) || folders::get(&mut tx, wanted.folder_id).await?.is_none() {
        let text = "The folder was not found.".to_owned();
        return Err(AgentError::Invalid("folder_id", text));
    }
    if let Some(id) = wanted.host_id {
        let host = hosts::get(&mut tx, id, false).await?;
        if !host.is_some_and(|h| sees(h.folder_id)) {
            let text = "The host was not found.".to_owned();
            return Err(AgentError::Invalid("host_id", text));
        }
    }
    let server = server_key(&mut tx, keys).await?.public();
    let text = InstallToken::generate(server)?.text();
    let new = NewToken {
        name,
        prefix: &text[..PREFIX.len() + 4],
        token_hash: &hash(&text),
        folder_id: wanted.folder_id,
        host_id: wanted.host_id,
        max_uses,
        networks: &networks,
        created_by: access.user_id,
        hours,
    };
    let id = store::add_token(&mut tx, &new).await?;
    let detail = json!({
        "name": name, "folder_id": wanted.folder_id, "hosts": wanted.host_id.map(|h| [h]),
        "max_uses": max_uses, "hours": hours,
        "networks": networks.iter().map(ToString::to_string).collect::<Vec<_>>(),
    });
    log(&mut tx, (actor, origin), "agent_token.create", id, detail).await?;
    let made = store::tokens(&mut tx, Some(id)).await?.pop();
    tx.commit().await?;
    Ok((text, made.ok_or(AgentError::TokenNotFound)?))
}

/// Takes a token back. Agents that came in with it stay.
pub async fn revoke(store: &Store, id: i64, who: (&Actor, &Origin)) -> Result<(), AgentError> {
    let mut tx = store.pool().begin().await?;
    let token = store::tokens(&mut tx, Some(id)).await?.pop();
    let token = token.ok_or(AgentError::TokenNotFound)?;
    if !store::revoke_token(&mut tx, id).await? {
        return Err(AgentError::TokenNotFound);
    }
    let detail = json!({ "name": token.name, "uses": token.uses });
    log(&mut tx, who, "agent_token.revoke", id, detail).await?;
    tx.commit().await?;
    Ok(())
}

async fn log(
    conn: &mut PgConnection,
    (actor, origin): (&Actor, &Origin),
    action: &str,
    id: i64,
    detail: serde_json::Value,
) -> Result<(), AgentError> {
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("agent_token", &id.to_string())),
        detail,
    };
    audit::audit(conn, actor, origin, &event).await?;
    Ok(())
}

/// Why a token does not let an agent in; `None` when it does.
pub(super) fn refused(token: &Token, from: Option<IpAddr>) -> Option<&'static str> {
    let here =
        token.networks.is_empty() || from.is_some_and(|ip| token.networks.iter().any(|n| n.contains(&ip)));
    if token.revoked {
        Some("revoked_token")
    } else if token.uses >= token.max_uses {
        Some("used_token")
    } else if token.expired {
        Some("expired_token")
    } else if !here {
        Some("wrong_address")
    } else {
        None
    }
}
