//! `/api/v2/parents` (phase 4, B5): parents Sentinel found and is not certain
//! of, and `/api/v2/system/place`: where Sentinel is plugged in. Developer
//! notes: `v2/docs/dev/connections.md`.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::found_parents::{self as store, Proposal};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::connections::parents;

/// Most answers in one request.
const MAX_PAIRS: usize = 5_000;

/// The `/api/v2/parents` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/found", get(list))
        .route("/found/accept", post(accept))
        .route("/found/decline", post(decline))
}

/// Routes merged into `/api/v2/system`.
pub fn place_routes() -> Router<AppState> {
    Router::new().route("/place", get(place).put(set_place))
}

/// A host, by id and name.
#[derive(Debug, Serialize, ToSchema)]
pub struct NamedHost {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
}

/// A parent that waits for a yes or a no.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundParent {
    /// Id, for lists.
    pub id: i64,
    /// The host.
    pub host: NamedHost,
    /// What it seems to be reached through.
    pub parent: NamedHost,
    /// `links` or `traceroute`.
    pub source: String,
    /// How sure the link between them is: `both_ends`, `person`, `one_end`
    /// or `worked_out`; null for a traceroute.
    pub basis: Option<String>,
    /// Since when it waits (Unix seconds).
    pub found_at: i64,
}

/// What waits for an answer.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundParents {
    /// Sentinel knows where it is plugged in, or the first device of a site.
    /// Until then it finds nothing.
    pub place_known: bool,
    /// By the parent's name, then the host's.
    pub items: Vec<FoundParent>,
}

/// One answer.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ParentPair {
    /// The host.
    pub host_id: i64,
    /// Its parent.
    pub parent_id: i64,
}

/// Which ones are meant.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ParentAnswer {
    /// 1 to 5,000 of the list.
    pub items: Vec<ParentPair>,
}

/// How many were still waiting.
#[derive(Debug, Serialize, ToSchema)]
pub struct Answered {
    /// The number.
    pub count: usize,
}

/// Where Sentinel is plugged in.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlaceView {
    /// The host; null while it is not known.
    pub host: Option<NamedHost>,
    /// `person`, `address` (the host has Sentinel's own address) or
    /// `mac_table` (that switch has Sentinel on one of its ports).
    pub found_by: Option<String>,
}

/// A new place.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PlaceRequest {
    /// The device that Sentinel's server is plugged into; null to let
    /// Sentinel look for it.
    pub host_id: Option<i64>,
}

async fn waiting(state: &AppState, caller: &Caller) -> Result<(bool, Vec<Proposal>), ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let known = store::place(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .is_some()
        || !store::firsts(&mut conn)
            .await
            .map_err(ApiError::internal)?
            .is_empty();
    let scope = &caller.access.scope;
    let items = store::proposals(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|p| scope.sees_folder(p.host_folder) && scope.sees_folder(p.parent_folder))
        .collect();
    Ok((known, items))
}

/// Parents that Sentinel found and is not certain of.
#[utoipa::path(
    get, path = "/api/v2/parents/found", tag = "hosts",
    responses(
        (status = 200, description = "What waits for an answer", body = FoundParents),
        (status = 403, description = "Needs inventory.edit", body = super::ErrorBody),
    )
)]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<FoundParents>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let (place_known, items) = waiting(&state, &caller).await?;
    let host = |id, name| NamedHost { id, name };
    let items = items
        .into_iter()
        .map(|p| FoundParent {
            id: p.id,
            host: host(p.host_id, p.host),
            parent: host(p.parent_id, p.parent),
            source: p.source,
            basis: p.basis,
            found_at: p.found_at,
        })
        .collect();
    Ok(Json(FoundParents { place_known, items }))
}

async fn answer(
    state: &AppState,
    caller: &Caller,
    body: ParentAnswer,
    yes: bool,
) -> Result<Json<Answered>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    if body.items.is_empty() || body.items.len() > MAX_PAIRS {
        return Err(super::auth::field_error("items", "Choose 1 to 5,000."));
    }
    // One that is outside the person's sites is not on their list.
    let (_, seen) = waiting(state, caller).await?;
    let asked: std::collections::HashSet<(i64, i64)> =
        body.items.iter().map(|p| (p.host_id, p.parent_id)).collect();
    let pairs: Vec<(i64, i64)> = seen
        .iter()
        .map(|p| (p.host_id, p.parent_id))
        .filter(|p| asked.contains(p))
        .collect();
    let hosts: Vec<i64> = pairs.iter().map(|(h, _)| *h).collect();
    caller
        .require_on_hosts(&state.store, Permission::InventoryEdit, &hosts)
        .await?;
    let count = parents::answer(&state.store, &pairs, yes, &caller.actor(), &caller.origin())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Answered { count }))
}

/// Takes these parents. Sentinel keeps them up to date when a host moves.
#[utoipa::path(
    post, path = "/api/v2/parents/found/accept", tag = "hosts",
    request_body = ParentAnswer,
    responses(
        (status = 200, description = "How many were still waiting", body = Answered),
        (status = 403, description = "Needs inventory.edit on each host", body = super::ErrorBody),
        (status = 422, description = "None, or too many", body = super::ErrorBody),
    )
)]
pub async fn accept(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ParentAnswer>,
) -> Result<Json<Answered>, ApiError> {
    answer(&state, &caller, body, true).await
}

/// Does not want these parents. They are not proposed again.
#[utoipa::path(
    post, path = "/api/v2/parents/found/decline", tag = "hosts",
    request_body = ParentAnswer,
    responses(
        (status = 200, description = "How many were still waiting", body = Answered),
        (status = 403, description = "Needs inventory.edit on each host", body = super::ErrorBody),
        (status = 422, description = "None, or too many", body = super::ErrorBody),
    )
)]
pub async fn decline(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ParentAnswer>,
) -> Result<Json<Answered>, ApiError> {
    answer(&state, &caller, body, false).await
}

/// The device that Sentinel's server is plugged into.
#[utoipa::path(
    get, path = "/api/v2/system/place", tag = "system",
    responses(
        (status = 200, description = "Where Sentinel is", body = PlaceView),
        (status = 403, description = "Needs Manage settings, for every site", body = super::ErrorBody),
    )
)]
pub async fn place(State(state): State<AppState>, caller: Caller) -> Result<Json<PlaceView>, ApiError> {
    caller.require_all_sites(Permission::SettingsManage)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let p = store::place(&mut conn).await.map_err(ApiError::internal)?;
    let (host, found_by) = p
        .map(|p| {
            let host = NamedHost {
                id: p.host_id,
                name: p.name,
            };
            (host, p.found_by)
        })
        .unzip();
    Ok(Json(PlaceView { host, found_by }))
}

/// Says which device Sentinel's server is plugged into. What each host is
/// reached through follows from it.
#[utoipa::path(
    put, path = "/api/v2/system/place", tag = "system",
    request_body = PlaceRequest,
    responses(
        (status = 200, description = "Where Sentinel is", body = PlaceView),
        (status = 403, description = "Needs Manage settings, for every site", body = super::ErrorBody),
        (status = 422, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn set_place(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<PlaceRequest>,
) -> Result<Json<PlaceView>, ApiError> {
    caller.require_all_sites(Permission::SettingsManage)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    sentinel_store::host_parents::lock(&mut tx)
        .await
        .map_err(ApiError::internal)?;
    match body.host_id {
        Some(id) => {
            if !store::set_place(&mut tx, id, "person")
                .await
                .map_err(ApiError::internal)?
            {
                return Err(super::auth::field_error("host_id", "The host was not found."));
            }
        }
        None => store::forget_place(&mut tx).await.map_err(ApiError::internal)?,
    }
    tx.commit().await.map_err(ApiError::internal)?;
    let id = body.host_id.map(|i| i.to_string());
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: if id.is_some() { "place.set" } else { "place.forget" },
                outcome: Outcome::Success,
                target: id.as_deref().map(|i| ("host", i)),
                detail: json!({ "host_id": body.host_id }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    // What follows from it shows at once, not a minute later.
    parents::work_out(&state.store, None, crate::triggers::now())
        .await
        .map_err(ApiError::internal)?;
    place(State(state), caller).await
}
