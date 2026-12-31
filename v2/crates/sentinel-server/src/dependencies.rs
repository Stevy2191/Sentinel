//! Service dependencies (phase 2, C4, #73): "when A is CRITICAL, do not
//! alert for B". Developer notes: `v2/docs/dev/one-outage-one-alert.md`;
//! user-facing: `v2/help/one-outage-one-alert.md`.

use std::collections::BTreeSet;

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::service_dependencies::{self as store, Dependency};
use sentinel_store::services::{self, Service};
use sentinel_store::{Store, StoreError, hosts, lines};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::access::Scope;

/// Most services one can depend on.
const MAX: usize = 20;

/// What a service depends on, and what depends on it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DependenciesView {
    /// Services it depends on.
    pub depends_on: Vec<DependencyView>,
    /// Services that depend on it.
    pub needed_by: Vec<DependencyView>,
    /// Checks of the internet lines it runs over, at either end. Sentinel finds
    /// these by itself; they are not part of what is set.
    pub lines: Vec<DependencyView>,
    /// VPN tunnels that run over the line this checks, found the same way.
    pub over_line: Vec<DependencyView>,
    /// Those outside your sites. Changes leave them as they are.
    pub hidden: usize,
}

/// A service next to another.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DependencyView {
    /// Service id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// `ok`, `warning`, `critical`, `unknown` or `pending`; null while it is
    /// not checked.
    pub state: Option<String>,
}

/// New dependencies.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct DependenciesRequest {
    /// Services it depends on, on any host (at most 20).
    pub depends_on: Vec<i64>,
}

/// Why dependencies were refused.
#[derive(Debug, thiserror::Error)]
pub enum DependencyError {
    /// No such service (for this person).
    #[error("The service was not found.")]
    NotFound,
    /// They are wrong.
    #[error("{0}")]
    Invalid(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for DependencyError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

async fn seen(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<Option<Service>, StoreError> {
    let Some(s) = services::get(conn, id, false).await? else {
        return Ok(None);
    };
    let host = hosts::get(conn, s.host_id, false).await?;
    Ok(host.filter(|h| scope.sees_folder(h.folder_id)).map(|_| s))
}

fn split(scope: &Scope, all: Vec<Dependency>) -> (Vec<DependencyView>, usize) {
    let n = all.len();
    let seen: Vec<DependencyView> = all
        .into_iter()
        .filter(|d| scope.sees_folder(d.folder_id))
        .map(|d| DependencyView {
            id: d.id,
            name: d.name,
            host_id: d.host_id,
            host: d.host,
            state: d.state,
        })
        .collect();
    let hidden = n - seen.len();
    (seen, hidden)
}

/// A service's dependencies, both ways.
pub async fn get(
    conn: &mut PgConnection,
    scope: &Scope,
    service: i64,
) -> Result<DependenciesView, DependencyError> {
    seen(conn, scope, service)
        .await?
        .ok_or(DependencyError::NotFound)?;
    let (depends_on, a) = split(scope, store::list(conn, service, false).await?);
    let (needed_by, b) = split(scope, store::list(conn, service, true).await?);
    let (on_lines, c) = split(scope, lines::list(conn, service, false).await?);
    let (over_line, d) = split(scope, lines::list(conn, service, true).await?);
    Ok(DependenciesView {
        depends_on,
        needed_by,
        lines: on_lines,
        over_line,
        hidden: a + b + c + d,
    })
}

/// Sets what a service depends on. The caller checks that the person may
/// edit its host.
pub async fn set(
    store_: &Store,
    scope: &Scope,
    service: i64,
    depends_on: &[i64],
    actor: &Actor,
    origin: &Origin,
) -> Result<DependenciesView, DependencyError> {
    let mut tx = store_.pool().begin().await?;
    let out = set_in(&mut tx, scope, service, depends_on, actor, origin).await?;
    tx.commit().await?;
    Ok(out)
}

/// [`set`] inside a transaction.
pub(crate) async fn set_in(
    tx: &mut PgConnection,
    scope: &Scope,
    service: i64,
    depends_on: &[i64],
    actor: &Actor,
    origin: &Origin,
) -> Result<DependenciesView, DependencyError> {
    if depends_on.len() > MAX {
        return Err(DependencyError::Invalid("Choose 20 services at most.".to_owned()));
    }
    store::lock(&mut *tx).await?;
    let own = seen(&mut *tx, scope, service)
        .await?
        .ok_or(DependencyError::NotFound)?;
    let before = names(&mut *tx, service).await?;
    let wanted: BTreeSet<i64> = depends_on.iter().copied().collect();
    let (now, _) = split(scope, store::list(&mut *tx, service, false).await?);
    for d in now.iter().filter(|d| !wanted.contains(&d.id)) {
        store::remove(&mut *tx, service, d.id).await?;
    }
    for on in wanted {
        let Some(s) = seen(&mut *tx, scope, on).await? else {
            return Err(DependencyError::Invalid("A service was not found.".to_owned()));
        };
        if store::depends(&mut *tx, on, service).await? {
            return Err(DependencyError::Invalid(format!(
                "{} would depend on itself.",
                s.name
            )));
        }
        store::add(&mut *tx, service, on).await?;
    }
    let after = names(&mut *tx, service).await?;
    if after != before {
        let side =
            |on: Vec<String>| Some(json!({"name": own.name, "host_id": own.host_id, "depends_on": on}));
        audit::record_change(
            &mut *tx,
            actor,
            origin,
            &Change {
                object_type: "service",
                object_id: &service.to_string(),
                action: ChangeAction::Update,
                before: side(before),
                after: side(after),
            },
        )
        .await?;
    }
    let out = get(&mut *tx, scope, service).await?;
    Ok(out)
}

async fn names(conn: &mut PgConnection, service: i64) -> Result<Vec<String>, StoreError> {
    Ok(store::list(conn, service, false)
        .await?
        .into_iter()
        .map(|d| format!("{} / {}", d.host, d.name))
        .collect())
}
