//! Redundancy groups of a site (phase 3, F2). Who sees the site sees them;
//! changing them needs what changing the site needs. Developer notes:
//! `v2/docs/dev/redundancy.md`.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::redundancy::{self as store, Group, GroupFields, Member, Thing};
use sentinel_store::{StoreError, circuits, folders, hosts};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::circuits::site;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::ingest::Judge;
use crate::redundancy::{self, member_state, over_backup};

/// Most groups of a site.
const MAX: i64 = 50;
/// Most members of a group.
const MAX_MEMBERS: usize = 20;
const SEVERITIES: [&str; 5] = ["information", "warning", "average", "high", "disaster"];

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/folders/{id}/redundancy", get(list).post(create))
        .route("/redundancy/{id}", get(read).put(update).delete(remove))
}

/// Something in a group: a circuit, a port or a host.
#[derive(Debug, Serialize, ToSchema)]
pub struct GroupMemberView {
    /// `circuit`, `port` or `host`.
    pub kind: String,
    /// The id of that.
    pub id: i64,
    /// The circuit, "fw-hq-01 wan1", or the host; `null` when it is on a
    /// device that you may not see.
    pub name: Option<String>,
    /// The device that says how it is; `null` when you may not see it.
    pub host_id: Option<i64>,
    /// `primary` or `backup`.
    pub used_for: String,
    /// `up`, `down`, `off` (turned off on purpose) or `unknown`.
    pub state: String,
    /// It is what carries the traffic now.
    pub in_use: bool,
    /// The way to the group's address goes over it.
    pub on_route: bool,
}

/// What backs each other up.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = RedundancyGroupView)]
pub struct GroupView {
    /// Id.
    pub id: i64,
    /// Its site.
    pub site_id: i64,
    /// Name.
    pub name: String,
    /// `ok` (all up), `one_down`, `on_backup`, `all_down` or `unknown` (the
    /// devices do not answer).
    pub state: String,
    /// Since when (Unix seconds).
    pub since: i64,
    /// What is in it, in the order you gave.
    pub members: Vec<GroupMemberView>,
    /// Severity when one is down; `null`: nobody is told.
    pub one_down: Option<String>,
    /// Severity when it runs on a backup; `null`: nobody is told.
    pub on_backup: Option<String>,
    /// Severity when all are down.
    pub all_down: String,
    /// The site that cannot be reached when all are down.
    pub cuts_off: Option<i64>,
    /// Its check, which has the problems and the history.
    pub service_id: Option<i64>,
    /// An address or DNS name on the other side. Sentinel traces the way to
    /// it every minute.
    pub route_to: Option<String>,
    /// When that was last done (Unix seconds).
    pub route_at: Option<i64>,
    /// Why it failed.
    pub route_error: Option<String>,
}

/// Something to put into a group.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupMemberRequest {
    /// `circuit`, `port` or `host`.
    pub kind: String,
    /// The id of that.
    pub id: i64,
    /// `primary` or `backup`.
    pub used_for: String,
}

/// A group.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = RedundancyGroupRequest)]
pub struct GroupRequest {
    /// 1 to 100 characters. Its check gets this name too.
    pub name: String,
    /// 2 to 20.
    pub members: Vec<GroupMemberRequest>,
    /// `information`, `warning`, `average`, `high`, `disaster`, or `null` to
    /// tell nobody.
    pub one_down: Option<String>,
    /// See `one_down`.
    pub on_backup: Option<String>,
    /// As `one_down`, but never `null`.
    pub all_down: String,
    /// The site that cannot be reached when all are down: its hosts then
    /// make no problems of their own.
    #[serde(default)]
    pub cuts_off: Option<i64>,
    /// An address or DNS name on the other side, behind its router. When the
    /// way to it goes over a backup, the group runs on a backup.
    #[serde(default)]
    pub route_to: Option<String>,
}

fn sees(caller: &Caller, m: &Member) -> bool {
    m.folder_id.is_none_or(|f| caller.access.scope.sees_folder(f))
}

fn thing(t: Thing) -> (&'static str, i64) {
    match t {
        Thing::Circuit(id) => ("circuit", id),
        Thing::Port(id) => ("port", id),
        Thing::Host(id) => ("host", id),
    }
}

fn view(caller: &Caller, g: Group, members: Vec<Member>) -> GroupView {
    // Without a primary that is up, it is a backup that is used.
    let up = |m: &Member| member_state(m) == "up";
    let primary = members.iter().any(|m| up(m) && m.used_for == "primary");
    let diverted = over_backup(&members).is_some();
    let member = |m: Member| {
        let (kind, id) = thing(m.thing);
        let seen = sees(caller, &m);
        GroupMemberView {
            kind: kind.to_owned(),
            id,
            state: member_state(&m).to_owned(),
            in_use: up(&m)
                && if diverted {
                    m.way_out && m.used_for == "backup"
                } else {
                    (m.used_for == "primary") == primary
                },
            on_route: m.on_route,
            host_id: m.device_id.filter(|_| seen),
            name: (seen || kind == "circuit").then_some(m.name),
            used_for: m.used_for,
        }
    };
    GroupView {
        id: g.id,
        site_id: g.folder_id,
        name: g.fields.name,
        state: if g.known { g.state } else { "unknown".to_owned() },
        since: g.since,
        members: members.into_iter().map(member).collect(),
        one_down: g.fields.one_down,
        on_backup: g.fields.on_backup,
        all_down: g.fields.all_down,
        cuts_off: g.fields.cuts_off,
        service_id: g.service_id,
        route_to: g.fields.route_to,
        route_at: g.route_at,
        route_error: g.route_error,
    }
}

fn not_found() -> ApiError {
    ApiError::NotFound("The redundancy group was not found.".to_owned())
}

fn taken(e: StoreError) -> ApiError {
    match e.unique_violation() {
        Some("redundancy_groups_name") => {
            ApiError::Conflict("This site has a redundancy group with that name already.".to_owned())
        }
        Some(_) => ApiError::Conflict(
            "The device of its first member has a check with that name already. Choose another name."
                .to_owned(),
        ),
        None => ApiError::internal(e),
    }
}

/// The body, checked: every member has to be something the caller sees, or
/// what was in the group already.
async fn checked(
    conn: &mut PgConnection,
    caller: &Caller,
    body: GroupRequest,
    before: &BTreeSet<Thing>,
) -> Result<(GroupFields, Vec<(Thing, bool)>), ApiError> {
    let mut wrong: BTreeMap<String, String> = BTreeMap::new();
    let mut no = |field: &str, why: &str| {
        wrong.entry(field.to_owned()).or_insert_with(|| why.to_owned());
    };
    let name = body.name.trim().to_owned();
    if name.is_empty()
        || name.chars().count() > 100
        || name.chars().any(char::is_control)
        || name.starts_with('@')
    {
        no("name", "1 to 100 characters on one line, not starting with @.");
    }
    let severity = |s: &str| SEVERITIES.contains(&s);
    for (field, s) in [
        ("one_down", body.one_down.as_deref()),
        ("on_backup", body.on_backup.as_deref()),
        ("all_down", Some(body.all_down.as_str())),
    ] {
        if s.is_some_and(|s| !severity(s)) {
            no(field, "Choose a severity.");
        }
    }
    let n = body.members.len();
    if !(2..=MAX_MEMBERS).contains(&n) {
        no(
            "members",
            "Choose 2 to 20: one alone has nothing that backs it up.",
        );
    }
    let scope = &caller.access.scope;
    let mut members = Vec::with_capacity(n.min(MAX_MEMBERS));
    let mut seen = BTreeSet::new();
    for m in body.members.iter().take(MAX_MEMBERS) {
        let what = match m.kind.as_str() {
            "circuit" => Thing::Circuit(m.id),
            "port" => Thing::Port(m.id),
            "host" => Thing::Host(m.id),
            _ => {
                no("members", "Each is a circuit, a port or a host.");
                continue;
            }
        };
        if !matches!(m.used_for.as_str(), "primary" | "backup") {
            no("members", "Each is primary or backup.");
        }
        if !seen.insert(what) {
            no("members", "Something is in it twice.");
        }
        let folder = match what {
            Thing::Circuit(id) => circuits::site(&mut *conn, id).await,
            Thing::Port(id) => circuits::port_host(&mut *conn, id).await.map(|h| h.map(|h| h.1)),
            Thing::Host(id) => hosts::get(&mut *conn, id, false)
                .await
                .map(|h| h.map(|h| h.folder_id)),
        }
        .map_err(ApiError::internal)?;
        if !folder.is_some_and(|f| before.contains(&what) || scope.sees_folder(f)) {
            no("members", "Something in it does not exist any more.");
        }
        members.push((what, m.used_for == "backup"));
    }
    if let Some(id) = body.cuts_off {
        let found = folders::get(&mut *conn, id).await.map_err(ApiError::internal)?;
        if !found.is_some_and(|f| f.is_site && scope.sees_folder(f.id)) {
            no("cuts_off", "Choose a site.");
        }
    }
    let route_to = body
        .route_to
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    if let Some(Err(why)) = route_to.as_deref().map(redundancy::may_trace) {
        wrong.insert("route_to".to_owned(), why.to_owned());
    }
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    let fields = GroupFields {
        name,
        one_down: body.one_down,
        on_backup: body.on_backup,
        all_down: body.all_down,
        cuts_off: body.cuts_off,
        route_to,
    };
    Ok((fields, members))
}

/// A group with its members.
async fn one(conn: &mut PgConnection, id: i64) -> Result<(Group, Vec<Member>), ApiError> {
    let found = store::list(&mut *conn, None, Some(id))
        .await
        .map_err(ApiError::internal)?;
    let group = found.into_iter().next().ok_or_else(not_found)?;
    let members = store::members(conn, &[id]).await.map_err(ApiError::internal)?;
    Ok((group, members))
}

/// As the audit log has it.
fn logged((g, members): &(Group, Vec<Member>)) -> Value {
    let f = &g.fields;
    json!({
        "site": g.folder_id, "name": f.name, "one_down": f.one_down, "on_backup": f.on_backup,
        "all_down": f.all_down, "cuts_off": g.cuts_off_name, "route_to": f.route_to,
        "members": members.iter().map(|m| format!("{} ({})", m.name, m.used_for)).collect::<Vec<_>>(),
    })
}

async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    id: i64,
    action: ChangeAction,
    (before, after): (Option<Value>, Option<Value>),
) -> Result<(), ApiError> {
    let change = Change {
        object_type: "redundancy_group",
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// Gives the group what was chosen and its check. Every member needs a
/// device that can say how it is.
async fn fill(conn: &mut PgConnection, id: i64, things: &[(Thing, bool)]) -> Result<(), ApiError> {
    store::set_members(&mut *conn, id, things)
        .await
        .map_err(ApiError::internal)?;
    let members = store::members(&mut *conn, &[id])
        .await
        .map_err(ApiError::internal)?;
    if let Some(m) = members.iter().find(|m| m.device_id.is_none()) {
        let why = format!(
            "{} has no port yet, so Sentinel cannot tell how it is. Choose its port first.",
            m.name
        );
        return Err(super::auth::field_error("members", &why));
    }
    redundancy::settle_check(conn, id, &members).await.map_err(taken)
}

/// Looks at the group right away, and shows it.
async fn shown(state: &AppState, caller: &Caller, id: i64) -> Result<GroupView, ApiError> {
    redundancy::look(
        &state.store,
        &mut Judge::default(),
        Some(id),
        crate::health::now(),
    )
    .await
    .map_err(ApiError::internal)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (group, members) = one(&mut conn, id).await?;
    Ok(view(caller, group, members))
}

/// What backs each other up on a site, and how it is.
#[utoipa::path(get, path = "/api/v2/folders/{id}/redundancy", tag = "folders",
    params(("id" = i64, Path, description = "Id of the site")),
    responses((status = 200, body = [GroupView]), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The folder is no site", body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<GroupView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    site(&mut conn, &caller, id).await?;
    let groups = store::list(&mut conn, Some(id), None)
        .await
        .map_err(ApiError::internal)?;
    let ids: Vec<i64> = groups.iter().map(|g| g.id).collect();
    let mut members: BTreeMap<i64, Vec<Member>> = BTreeMap::new();
    for m in store::members(&mut conn, &ids)
        .await
        .map_err(ApiError::internal)?
    {
        members.entry(m.group_id).or_default().push(m);
    }
    let all = groups.into_iter().map(|g| {
        let members = members.remove(&g.id).unwrap_or_default();
        view(&caller, g, members)
    });
    Ok(Json(all.collect()))
}

/// Adds a group, with a check on the device of its first member.
#[utoipa::path(post, path = "/api/v2/folders/{id}/redundancy", tag = "folders", request_body = GroupRequest,
    params(("id" = i64, Path, description = "Id of the site")),
    responses((status = 201, body = GroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "The name is taken, or the folder is no site", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<GroupRequest>,
) -> Result<(StatusCode, Json<GroupView>), ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    site(&mut tx, &caller, id).await?;
    let (fields, things) = checked(&mut tx, &caller, body, &BTreeSet::new()).await?;
    let new = store::insert(&mut tx, id, &fields, MAX)
        .await
        .map_err(taken)?
        .ok_or_else(|| ApiError::Conflict(format!("A site has at most {MAX} redundancy groups.")))?;
    fill(&mut tx, new, &things).await?;
    let now = logged(&one(&mut tx, new).await?);
    record(&mut tx, &caller, new, ChangeAction::Create, (None, Some(now))).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(shown(&state, &caller, new).await?)))
}

/// The group as it is, locked, when the caller sees its site.
async fn locked(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<(Group, Vec<Member>), ApiError> {
    store::site(&mut *conn, id)
        .await
        .map_err(ApiError::internal)?
        .filter(|f| caller.access.scope.sees_folder(*f))
        .ok_or_else(not_found)?;
    one(conn, id).await
}

/// One group, and how it is.
#[utoipa::path(get, path = "/api/v2/redundancy/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 200, body = GroupView), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<GroupView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (group, members) = one(&mut conn, id).await?;
    if !caller.access.scope.sees_folder(group.folder_id) {
        return Err(not_found());
    }
    Ok(Json(view(&caller, group, members)))
}

/// Changes a group; everything is replaced by what is given. When the
/// device that has its check is no longer part of it, the check moves and
/// its history starts again.
#[utoipa::path(put, path = "/api/v2/redundancy/{id}", tag = "folders", request_body = GroupRequest,
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 200, body = GroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<GroupRequest>,
) -> Result<Json<GroupView>, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = locked(&mut tx, &caller, id).await?;
    let before = was.1.iter().map(|m| m.thing).collect();
    let (fields, things) = checked(&mut tx, &caller, body, &before).await?;
    store::update(&mut tx, id, &fields).await.map_err(taken)?;
    fill(&mut tx, id, &things).await?;
    let now = one(&mut tx, id).await?;
    let change = (Some(logged(&was)), Some(logged(&now)));
    record(&mut tx, &caller, id, ChangeAction::Update, change).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(shown(&state, &caller, id).await?))
}

/// Deletes a group and its check. What was in it stays.
#[utoipa::path(delete, path = "/api/v2/redundancy/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = locked(&mut tx, &caller, id).await?;
    let g = &was.0;
    if let Some(((service, host), name)) = g.service_id.zip(g.check_host).zip(g.check_name.as_deref()) {
        crate::services::remove_in(&mut tx, service, host, name, "The redundancy group was deleted")
            .await
            .map_err(ApiError::internal)?;
    }
    store::delete(&mut tx, id).await.map_err(ApiError::internal)?;
    record(
        &mut tx,
        &caller,
        id,
        ChangeAction::Delete,
        (Some(logged(&was)), None),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
