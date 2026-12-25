//! Earlier versions of the configuration (phase 2, F2): every change to
//! folders, rules, tags, host groups, time periods and alerting is saved,
//! and an administrator can go back to an earlier version. Developer notes:
//! `v2/docs/dev/config-versions.md`; user-facing:
//! `v2/help/earlier-versions.md`.

mod doc;
mod names;
mod restore;
mod share;

use std::time::Duration;

use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::config_versions::{self as store, NewVersion, Version};
use sentinel_store::{Store, StoreError, locks};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use utoipa::ToSchema;

use doc::{Captured, diff, odd};
pub use doc::{ConfigChange, Happened, Part};
pub use restore::Kept;
use restore::Restore;
pub use share::{ImportPlan, RuleReach, Section, export, import, preview_import};

use crate::settings::Settings;

/// How often the configuration is looked at.
const EVERY: Duration = Duration::from_secs(20);
/// Looked at in any case this often (in rounds), for a change whose audit
/// entry was committed after a newer one.
const ANYWAY: u32 = 30;

/// Why something was refused.
#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    /// No such version.
    #[error("The version was not found.")]
    NotFound,
    /// Someone changed something since the preview.
    #[error("The configuration was changed in the meantime. Look at the changes again.")]
    Changed,
    /// It is as it was then.
    #[error("Nothing would change.")]
    Same,
    /// It cannot be read.
    #[error("{0}")]
    Unreadable(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for VersionError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// A saved version.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct VersionView {
    /// Id.
    pub id: i64,
    /// When it was saved (Unix seconds).
    pub at: i64,
    /// Who made the changes.
    pub people: Vec<String>,
    /// It was made by going back to the version of this time (Unix
    /// seconds).
    pub restored_from: Option<i64>,
    /// What differs from the version before.
    #[schema(value_type = Vec<ConfigChange>)]
    pub changes: Value,
    /// The oldest one that is kept, so there is nothing to compare it with.
    pub first: bool,
}

/// What going back to a version does.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RestorePlan {
    /// What changes.
    pub changes: Vec<ConfigChange>,
    /// What stays as it is now, and why.
    pub kept: Vec<Kept>,
    /// The configuration this was worked out for; send it back to go
    /// ahead.
    pub based_on: String,
}

/// A fingerprint of the configuration as it is.
pub(crate) async fn state(conn: &mut PgConnection) -> Result<String, StoreError> {
    fingerprint(&Captured::read(conn).await?)
}

fn fingerprint(c: &Captured) -> Result<String, StoreError> {
    digest(&(&c.doc, &c.ids))
}

fn digest(of: &impl Serialize) -> Result<String, StoreError> {
    let text = serde_json::to_string(of).map_err(odd)?;
    Ok(Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Saves the configuration if it differs from the newest version. Returns
/// whether it did.
async fn save(
    conn: &mut PgConnection,
    now: &Captured,
    restored_from: Option<i64>,
) -> Result<bool, StoreError> {
    let audit_id = store::newest_change(conn).await?;
    let last = store::newest(conn).await?;
    let (changes, people) = match &last {
        None => (Vec::new(), Vec::new()),
        Some(l) => {
            // One that cannot be read (of a newer Sentinel) says nothing.
            let changes = Captured::saved(l).map(|was| diff(&was, now)).ok();
            if changes.as_ref().is_some_and(Vec::is_empty) {
                return Ok(false);
            }
            (
                changes.unwrap_or_default(),
                store::people(conn, l.audit_id, audit_id).await?,
            )
        }
    };
    store::insert(
        conn,
        &NewVersion {
            people: &people,
            audit_id,
            restored_from,
            changes: &serde_json::to_value(changes).map_err(odd)?,
            doc: &serde_json::to_value(&now.doc).map_err(odd)?,
            ids: &serde_json::to_value(&now.ids).map_err(odd)?,
        },
    )
    .await?;
    Ok(true)
}

/// Saves the configuration as a version if something changed.
pub async fn save_now(store_: &Store) -> Result<bool, StoreError> {
    let mut tx = store_.pool().begin().await?;
    store::lock(&mut tx).await?;
    let now = Captured::read(&mut tx).await?;
    let saved = save(&mut tx, &now, None).await?;
    tx.commit().await?;
    Ok(saved)
}

/// Saves versions in the background.
pub fn spawn(store_: Store) {
    tokio::spawn(async move {
        let mut seen = None;
        let mut round = 0;
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            round = (round + 1) % ANYWAY;
            let looked = async {
                let mut conn = store_.pool().acquire().await?;
                let newest = store::newest_change(&mut conn).await?;
                drop(conn);
                if seen != Some(newest) || round == 0 {
                    save_now(&store_).await?;
                }
                Ok::<_, StoreError>(newest)
            }
            .await;
            match looked {
                Ok(newest) => seen = Some(newest),
                Err(e) => tracing::error!(error = %e, "the configuration could not be saved as a version"),
            }
        }
    });
}

/// Versions, newest first, older than `before`.
pub async fn list(
    conn: &mut PgConnection,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<VersionView>, StoreError> {
    let mut all = store::list(conn, before, limit + 1).await?;
    let more = all.len() as i64 > limit;
    all.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    let count = all.len();
    Ok(all
        .into_iter()
        .enumerate()
        .map(|(i, v): (usize, Version)| VersionView {
            id: v.id,
            at: v.at,
            people: v.people,
            restored_from: v.restored_from,
            changes: v.changes,
            first: !more && i + 1 == count,
        })
        .collect())
}

/// A version's document.
pub async fn document(conn: &mut PgConnection, id: i64) -> Result<Value, VersionError> {
    Ok(store::content(conn, id).await?.ok_or(VersionError::NotFound)?.doc)
}

/// Who goes back.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    /// The person.
    pub actor: &'a Actor,
    /// Where from.
    pub origin: &'a Origin,
}

async fn go_back(
    conn: &mut PgConnection,
    store_: &Store,
    settings: &Settings,
    id: i64,
    who: Who<'_>,
) -> Result<(RestorePlan, Captured), VersionError> {
    store::lock(conn).await?;
    // Before the first audit entry, or two changes wait for each other.
    locks::configuration(conn).await?;
    let content = store::content(conn, id).await?.ok_or(VersionError::NotFound)?;
    let to = Captured::saved(&content).map_err(VersionError::Unreadable)?;
    let before = Captured::read(conn).await?;
    let based_on = fingerprint(&before)?;
    let kept = Restore {
        store: store_,
        settings,
        to: &to,
        actor: who.actor,
        origin: who.origin,
        only_add: false,
    }
    .run(conn)
    .await?;
    let after = Captured::read(conn).await?;
    let plan = RestorePlan {
        changes: diff(&before, &after),
        kept,
        based_on,
    };
    Ok((plan, after))
}

/// What going back to a version would do. It is tried out and undone, so
/// this is what really happens.
pub async fn preview(
    store_: &Store,
    settings: &Settings,
    id: i64,
    who: Who<'_>,
) -> Result<RestorePlan, VersionError> {
    let mut tx = store_.pool().begin().await?;
    let done = go_back(&mut tx, store_, settings, id, who).await;
    tx.rollback().await?;
    Ok(done?.0)
}

/// Goes back to a version, if the configuration is still the one the
/// preview was `based_on`.
pub async fn restore(
    store_: &Store,
    settings: &Settings,
    id: i64,
    based_on: &str,
    who: Who<'_>,
) -> Result<RestorePlan, VersionError> {
    // So that this can be undone too.
    save_now(store_).await?;
    let mut tx = store_.pool().begin().await?;
    let (plan, after) = go_back(&mut tx, store_, settings, id, who).await?;
    if plan.based_on != based_on {
        return Err(VersionError::Changed);
    }
    if plan.changes.is_empty() {
        return Err(VersionError::Same);
    }
    save(&mut tx, &after, Some(id)).await?;
    audit::audit(
        &mut tx,
        who.actor,
        who.origin,
        &AuditEvent {
            action: "config_version.restore",
            outcome: Outcome::Success,
            target: Some(("config_version", &id.to_string())),
            detail: json!({
                "changes": plan.changes.len(),
                "kept": plan.kept.iter().map(|k| format!("{}: {}", k.name, k.why)).collect::<Vec<_>>(),
            }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(plan)
}
