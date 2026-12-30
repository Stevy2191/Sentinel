//! Which AI assistants there are, and what each may do. Each has a key of
//! its own; it is nobody's account, so shutting one out touches nobody else.
//! Only administrators, in a browser, get here (`api::assistants`).

use std::net::IpAddr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sentinel_store::assistants::{self as store, Assistant};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::api::auth::{Caller, field_error};
use crate::api::{ApiError, AppState};
use crate::api_tokens::token_hash;

/// Every key starts with this, so secret scanners can spot one, and it is
/// never taken for an API token.
pub(super) const KEY_PREFIX: &str = "sntlai_";
/// Most assistants.
const MOST: usize = 50;

fn new_key() -> Result<String, ApiError> {
    secret(KEY_PREFIX)
}

/// A new secret that starts with `prefix`.
pub(super) fn secret(prefix: &str) -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// Only an administrator who is here in person.
pub fn require(caller: &Caller) -> Result<(), ApiError> {
    caller.require_person()?;
    if caller.access.admin {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn not_found() -> ApiError {
    ApiError::NotFound("The assistant was not found.".to_owned())
}

pub(super) async fn note(
    conn: &mut PgConnection,
    caller: &Caller,
    action: &str,
    id: i64,
    detail: Value,
) -> Result<(), ApiError> {
    audit::audit(
        conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("assistant", &id.to_string())),
            detail,
        },
    )
    .await
    .map(drop)
    .map_err(ApiError::internal)
}

/// The assistant with this key, unless it is shut out: id, name and whether
/// it may propose. Asked for each request, so a change counts at once.
pub async fn find(
    state: &AppState,
    key: &str,
    ip: Option<IpAddr>,
) -> Result<Option<(i64, String, bool)>, ApiError> {
    if !key.starts_with(KEY_PREFIX) || key.len() > 128 {
        return Ok(None);
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    store::find(&mut conn, &token_hash(key), ip)
        .await
        .map_err(ApiError::internal)
}

/// All of them, by name.
pub async fn list(state: &AppState, caller: &Caller) -> Result<Vec<Assistant>, ApiError> {
    require(caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    store::all(&mut conn).await.map_err(ApiError::internal)
}

pub(super) fn right_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if !(1..=64).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        return Err(field_error("name", "Use 1 to 64 characters, such as \"Claude\"."));
    }
    Ok(name)
}

pub(super) fn name_taken() -> ApiError {
    field_error("name", "An assistant has this name already.")
}

/// Refuses one more when there are too many.
pub(super) async fn room(conn: &mut PgConnection) -> Result<(), ApiError> {
    if store::all(conn).await.map_err(ApiError::internal)?.len() >= MOST {
        return Err(ApiError::Conflict(format!(
            "There are {MOST} assistants. Remove one first."
        )));
    }
    Ok(())
}

/// Adds one. Returns its id and its key, which is shown this once.
pub async fn add(
    state: &AppState,
    caller: &Caller,
    name: &str,
    may_propose: bool,
) -> Result<(i64, String), ApiError> {
    require(caller)?;
    let name = right_name(name)?;
    let key = new_key()?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    room(&mut tx).await?;
    let id = store::add(&mut tx, name, may_propose, &token_hash(&key))
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(name_taken)?;
    let detail = json!({ "name": name, "may_propose": may_propose });
    note(&mut tx, caller, "assistant.add", id, detail).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((id, key))
}

/// Lets it in or shuts it out, and says whether it may propose. What waits
/// of one that may not propose any more is refused.
pub async fn change(
    state: &AppState,
    caller: &Caller,
    id: i64,
    enabled: bool,
    may_propose: bool,
) -> Result<(), ApiError> {
    require(caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = store::lock(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    store::change(&mut tx, id, enabled, may_propose)
        .await
        .map_err(ApiError::internal)?;
    if !enabled || !may_propose {
        let why = if enabled {
            "It only looks now."
        } else {
            "It was shut out."
        };
        store::reject_all(&mut tx, id, why)
            .await
            .map_err(ApiError::internal)?;
    }
    if (was.enabled, was.may_propose) != (enabled, may_propose) {
        let action = match (was.enabled, enabled) {
            (true, false) => "assistant.shut_out",
            (false, true) => "assistant.let_in",
            _ => "assistant.change",
        };
        let detail = json!({ "name": was.name, "may_propose": may_propose });
        note(&mut tx, caller, action, id, detail).await?;
    }
    tx.commit().await.map_err(ApiError::internal)
}

/// Gives it another key, shown this once. The old one stops working.
pub async fn new_key_for(state: &AppState, caller: &Caller, id: i64) -> Result<String, ApiError> {
    require(caller)?;
    let key = new_key()?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = store::lock(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    if was.signs_in {
        return Err(ApiError::Conflict(
            "This one signs in and has no key. Connect it again in its app.".to_owned(),
        ));
    }
    store::new_key(&mut tx, id, &token_hash(&key))
        .await
        .map_err(ApiError::internal)?;
    note(
        &mut tx,
        caller,
        "assistant.new_key",
        id,
        json!({ "name": was.name }),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(key)
}

/// Removes it. Its key stops working, and what waits is refused.
pub async fn remove(state: &AppState, caller: &Caller, id: i64) -> Result<(), ApiError> {
    require(caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = store::lock(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    store::reject_all(&mut tx, id, "It was removed.")
        .await
        .map_err(ApiError::internal)?;
    store::remove(&mut tx, id).await.map_err(ApiError::internal)?;
    note(
        &mut tx,
        caller,
        "assistant.remove",
        id,
        json!({ "name": was.name }),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)
}
