//! Retired hosts (phase 3, I2): hosts that are down for so long that they
//! are likely gone. Sentinel only offers them; a person keeps or removes
//! them. Developer notes: `v2/docs/dev/retired-hosts.md`; user-facing:
//! `v2/help/retired-hosts.md`.

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::retired::{self as store, Retired};
use sentinel_store::{Store, hosts};
use serde_json::json;
use sqlx::PgConnection;

use crate::access::Scope;
use crate::hosts::{HostError, Hosts};
use crate::settings::{SettingDef, Settings, SettingsError};

/// Days down until a host is offered.
pub const SETTING: &str = "hosts.retired_after_days";

/// Why hosts were not kept or removed.
#[derive(Debug, thiserror::Error)]
pub enum RetiredError {
    /// It came back, or someone kept or paused it meanwhile.
    #[error("{0} is no longer on this list, so nothing was changed.")]
    NotOnList(String),
    /// Anything else.
    #[error(transparent)]
    Host(#[from] HostError),
}

impl From<sqlx::Error> for RetiredError {
    fn from(e: sqlx::Error) -> Self {
        Self::Host(e.into())
    }
}

impl From<sentinel_store::StoreError> for RetiredError {
    fn from(e: sentinel_store::StoreError) -> Self {
        Self::Host(e.into())
    }
}

/// The setting now.
pub async fn days(settings: &Settings) -> Result<i64, SettingsError> {
    let def = SettingDef::find(SETTING).expect("registered");
    Ok(settings.get(def).await?.as_i64().unwrap_or(30))
}

/// Locks the hosts, and makes sure that each is still on the list.
async fn still_there(conn: &mut PgConnection, days: i64, ids: &[i64]) -> Result<(), RetiredError> {
    let mut locked = Vec::with_capacity(ids.len());
    for id in ids {
        locked.push(
            hosts::get(&mut *conn, *id, true)
                .await?
                .ok_or(HostError::NotFound)?,
        );
    }
    let all: Vec<Retired> = store::list(conn, days).await?;
    match locked.into_iter().find(|h| !all.iter().any(|r| r.id == h.id)) {
        Some(h) => Err(RetiredError::NotOnList(h.name)),
        None => Ok(()),
    }
}

/// In order, so that two people at once wait for each other.
fn in_order(ids: &[i64]) -> Vec<i64> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Keeps hosts, all or none, until they have been up again.
pub async fn keep(
    store_: &Store,
    days: i64,
    ids: &[i64],
    actor: &Actor,
    origin: &Origin,
) -> Result<(), RetiredError> {
    let ids = in_order(ids);
    let mut tx = store_.pool().begin().await?;
    still_there(&mut tx, days, &ids).await?;
    for id in ids {
        store::keep(&mut tx, id).await?;
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "host",
                object_id: &id.to_string(),
                action: ChangeAction::Update,
                before: Some(json!({"kept_although_down": false})),
                after: Some(json!({"kept_although_down": true})),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Deletes hosts, all or none.
pub async fn remove(
    store_: &Store,
    scope: &Scope,
    days: i64,
    ids: &[i64],
    actor: &Actor,
    origin: &Origin,
) -> Result<(), RetiredError> {
    let ids = in_order(ids);
    let mut tx = store_.pool().begin().await?;
    still_there(&mut tx, days, &ids).await?;
    let hosts = Hosts::new(store_.clone());
    for id in ids {
        hosts.delete_in(&mut tx, scope, id, actor, origin).await?;
    }
    tx.commit().await?;
    Ok(())
}
