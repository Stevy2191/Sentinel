//! Host parents (phase 2, C3): which hosts a host is reached through, set by
//! hand; several are allowed, loops are not. Developer notes:
//! `v2/docs/dev/one-outage-one-alert.md`; user-facing:
//! `v2/help/one-outage-one-alert.md`.

use std::collections::BTreeSet;

use sentinel_state::HostState;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::host_parents::{self as store, Relative};
use sentinel_store::{Store, StoreError, found_parents, hosts};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::access::Scope;

/// Most parents of one host.
const MAX_PARENTS: usize = 20;
/// Most hosts behind one, in one request.
const MAX_CHILDREN: usize = 1_000;

/// Which hosts are next to a host.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RelativesView {
    /// The hosts it is reached through.
    pub parents: Vec<RelativeView>,
    /// The hosts right behind it.
    pub children: Vec<RelativeView>,
    /// Parents and children that are outside your sites. Changes leave
    /// them as they are.
    pub hidden: usize,
}

/// A host next to another.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RelativeView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `up`, `down`, `unreachable` or `pending`; null when it has no check
    /// of its own.
    pub state: Option<String>,
    /// Who says that one is behind the other: `person`, `links` (Sentinel
    /// found it from the links between devices) or `traceroute`.
    pub source: String,
}

/// What to leave out when someone chooses a host's parents or children.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RelativeChoicesView {
    /// The host and everything behind it: these cannot be its parents.
    pub not_parents: Vec<i64>,
    /// The host and everything it is reached through: these cannot be
    /// behind it.
    pub not_children: Vec<i64>,
    /// Hosts that could be behind it, but are behind another one already.
    pub elsewhere: Vec<ElsewhereView>,
}

/// A host that is behind another one.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ElsewhereView {
    /// Id.
    pub id: i64,
    /// The names of its parents, without those outside your sites.
    pub behind: Vec<String>,
}

/// New parents or children; what is left out stays.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct RelativesRequest {
    /// The hosts it is reached through (at most 20): the whole list. Left
    /// out, it stays.
    #[serde(default)]
    pub parents: Option<Vec<i64>>,
    /// The hosts right behind it (at most 1,000): the whole list. Left out,
    /// it stays.
    #[serde(default)]
    pub children: Option<Vec<i64>>,
}

/// Why parents were refused.
#[derive(Debug, thiserror::Error)]
pub enum ParentError {
    /// No such host (for this person).
    #[error("The host was not found.")]
    NotFound,
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ParentError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// What a host is when its own check says it is down: UNREACHABLE when the
/// hosts it is reached through are down too, with the reason.
pub(crate) async fn judged(
    conn: &mut PgConnection,
    host: i64,
    state: HostState,
    output: String,
) -> Result<(HostState, String), StoreError> {
    if state != HostState::Down || !store::cut_off(conn, host).await? {
        return Ok((state, output));
    }
    if let Some(site) = store::site_cut_off(conn, host).await? {
        return Ok((HostState::Unreachable, format!("{site} is unreachable. {output}")));
    }
    let names: Vec<String> = store::parents(conn, host)
        .await?
        .into_iter()
        .filter(|p| matches!(p.state.as_deref(), Some("down" | "unreachable")))
        .map(|p| p.name)
        .collect();
    let why = match names.as_slice() {
        [one] => format!("Behind {one}, which is down"),
        many => format!("Behind {}, which are down", many.join(" and ")),
    };
    Ok((HostState::Unreachable, format!("{why}. {output}")))
}

fn split(scope: &Scope, all: Vec<Relative>) -> (Vec<Relative>, usize) {
    let n = all.len();
    let seen: Vec<Relative> = all
        .into_iter()
        .filter(|r| scope.sees_folder(r.folder_id))
        .collect();
    let hidden = n - seen.len();
    (seen, hidden)
}

fn view(r: Relative) -> RelativeView {
    RelativeView {
        id: r.id,
        name: r.name,
        state: r.state,
        source: r.source,
    }
}

async fn host_in(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<Option<hosts::Host>, StoreError> {
    Ok(hosts::get(conn, id, false)
        .await?
        .filter(|h| scope.sees_folder(h.folder_id)))
}

/// A host's parents and children.
pub async fn get(conn: &mut PgConnection, scope: &Scope, host: i64) -> Result<RelativesView, ParentError> {
    host_in(conn, scope, host).await?.ok_or(ParentError::NotFound)?;
    let (parents, a) = split(scope, store::parents(conn, host).await?);
    let (children, b) = split(scope, store::children(conn, host).await?);
    Ok(RelativesView {
        parents: parents.into_iter().map(view).collect(),
        children: children.into_iter().map(view).collect(),
        hidden: a + b,
    })
}

/// What to leave out when choosing a host's parents or children. Hosts
/// outside the person's sites are not told.
pub async fn choices(
    conn: &mut PgConnection,
    scope: &Scope,
    host: i64,
) -> Result<RelativeChoicesView, ParentError> {
    host_in(conn, scope, host).await?.ok_or(ParentError::NotFound)?;
    let seen = |all: Vec<(i64, i64)>| -> Vec<i64> {
        all.into_iter()
            .filter(|(_, folder)| scope.sees_folder(*folder))
            .map(|(id, _)| id)
            .collect()
    };
    let not_parents = seen(store::below(conn, host).await?);
    let not_children = seen(store::above(conn, host).await?);
    let mut elsewhere: Vec<ElsewhereView> = Vec::new();
    for b in store::behind_others(conn, host).await? {
        if not_children.contains(&b.host_id) || !scope.sees_folder(b.folder_id) {
            continue;
        }
        if elsewhere.last().is_none_or(|e| e.id != b.host_id) {
            elsewhere.push(ElsewhereView {
                id: b.host_id,
                behind: Vec::new(),
            });
        }
        if let Some(e) = elsewhere
            .last_mut()
            .filter(|_| scope.sees_folder(b.parent_folder))
        {
            e.behind.push(b.parent);
        }
    }
    Ok(RelativeChoicesView {
        not_parents,
        not_children,
        elsewhere,
    })
}

/// The hosts whose parents a request changes: they are what is edited.
pub async fn changed(
    conn: &mut PgConnection,
    scope: &Scope,
    host: i64,
    r: &RelativesRequest,
) -> Result<BTreeSet<i64>, ParentError> {
    let mut out = BTreeSet::new();
    if r.parents.is_some() {
        out.insert(host);
    }
    if let Some(wanted) = &r.children {
        let (now, _) = split(scope, store::children(conn, host).await?);
        let now: BTreeSet<i64> = now.into_iter().map(|c| c.id).collect();
        out.extend(now.symmetric_difference(&wanted.iter().copied().collect()));
    }
    Ok(out)
}

/// Sets a host's parents and/or children. The caller checks that the person
/// may edit the hosts [`changed`] names.
pub async fn set(
    store_: &Store,
    scope: &Scope,
    host: i64,
    r: &RelativesRequest,
    actor: &Actor,
    origin: &Origin,
) -> Result<RelativesView, ParentError> {
    let mut tx = store_.pool().begin().await?;
    let out = set_in(&mut tx, scope, host, r, actor, origin).await?;
    tx.commit().await?;
    Ok(out)
}

/// [`set`] inside a transaction.
pub(crate) async fn set_in(
    tx: &mut PgConnection,
    scope: &Scope,
    host: i64,
    r: &RelativesRequest,
    actor: &Actor,
    origin: &Origin,
) -> Result<RelativesView, ParentError> {
    store::lock(&mut *tx).await?;
    host_in(&mut *tx, scope, host)
        .await?
        .ok_or(ParentError::NotFound)?;
    if r.parents.as_ref().is_some_and(|p| p.len() > MAX_PARENTS) {
        return Err(ParentError::Invalid(
            "parents",
            "Choose 20 hosts at most.".to_owned(),
        ));
    }
    if r.children.as_ref().is_some_and(|c| c.len() > MAX_CHILDREN) {
        return Err(ParentError::Invalid(
            "children",
            "Choose 1,000 hosts at most.".to_owned(),
        ));
    }
    let edited = changed(&mut *tx, scope, host, r).await?;
    let mut before = Vec::new();
    for h in &edited {
        before.push((*h, names(&mut *tx, *h).await?));
    }
    // What goes first, so that turning two hosts around is no loop.
    let mut add = Vec::new();
    if let Some(wanted) = &r.parents {
        let wanted: BTreeSet<i64> = wanted.iter().copied().collect();
        let (now, _) = split(scope, store::parents(&mut *tx, host).await?);
        for p in now.iter().filter(|p| !wanted.contains(&p.id)) {
            store::remove(&mut *tx, host, p.id).await?;
            not_again(&mut *tx, host, p.id, &p.source).await?;
        }
        add.extend(wanted.into_iter().map(|p| ("parents", host, p, p)));
    }
    if let Some(wanted) = &r.children {
        let wanted: BTreeSet<i64> = wanted.iter().copied().collect();
        let (now, _) = split(scope, store::children(&mut *tx, host).await?);
        for c in now.iter().filter(|c| !wanted.contains(&c.id)) {
            store::remove(&mut *tx, c.id, host).await?;
            not_again(&mut *tx, c.id, host, &c.source).await?;
        }
        add.extend(wanted.into_iter().map(|c| ("children", c, host, c)));
    }
    for (field, child, parent, other) in add {
        let Some(o) = host_in(&mut *tx, scope, other).await? else {
            return Err(ParentError::Invalid(field, "A host was not found.".to_owned()));
        };
        if store::is_behind(&mut *tx, parent, child).await? {
            return Err(ParentError::Invalid(
                field,
                format!("{} would be behind itself.", o.name),
            ));
        }
        store::add(&mut *tx, child, parent).await?;
    }
    for (h, was) in before {
        let is = names(&mut *tx, h).await?;
        if is == was {
            continue;
        }
        found_parents::by_person(&mut *tx, h).await?;
        let Some(row) = hosts::get(&mut *tx, h, false).await? else {
            continue;
        };
        audit::record_change(
            &mut *tx,
            actor,
            origin,
            &Change {
                object_type: "host",
                object_id: &h.to_string(),
                action: ChangeAction::Update,
                before: Some(json!({"name": row.name, "parents": was})),
                after: Some(json!({"name": row.name, "parents": is})),
            },
        )
        .await?;
    }
    let out = get(&mut *tx, scope, host).await?;
    Ok(out)
}

/// One that Sentinel found and a person takes away does not come back.
async fn not_again(conn: &mut PgConnection, host: i64, parent: i64, source: &str) -> Result<(), StoreError> {
    if source != "person" {
        found_parents::decline(conn, host, parent).await?;
    }
    Ok(())
}

pub(crate) async fn names(conn: &mut PgConnection, host: i64) -> Result<Vec<String>, StoreError> {
    Ok(store::parents(conn, host)
        .await?
        .into_iter()
        .map(|p| p.name)
        .collect())
}

/// Turns alerts of a host on or off (C4).
pub async fn set_alerts(
    store_: &Store,
    host: i64,
    on: bool,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ParentError> {
    let mut tx = store_.pool().begin().await?;
    set_alerts_in(&mut tx, host, on, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

/// [`set_alerts`] inside a transaction.
pub(crate) async fn set_alerts_in(
    tx: &mut PgConnection,
    host: i64,
    on: bool,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ParentError> {
    let row = hosts::get(&mut *tx, host, true)
        .await?
        .ok_or(ParentError::NotFound)?;
    if hosts::set_alerts(&mut *tx, host, on).await? {
        let side = |on: bool| Some(json!({"name": row.name, "alerts": on}));
        audit::record_change(
            &mut *tx,
            actor,
            origin,
            &Change {
                object_type: "host",
                object_id: &host.to_string(),
                action: ChangeAction::Update,
                before: side(!on),
                after: side(on),
            },
        )
        .await?;
    }
    Ok(())
}
