//! `/api/v2/hosts/retired` (phase 3, I2): hosts that are down for so long
//! that they are likely gone. Needs `inventory.edit`, and shows only hosts
//! the caller may edit. Developer notes: `v2/docs/dev/retired-hosts.md`.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::Caller;
use super::hosts::host_error;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::retired::{self, RetiredError};

/// Most hosts in one request.
const MAX_HOSTS: usize = 500;

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/retired", get(list))
        .route("/retired/keep", post(keep))
        .route("/retired/remove", post(remove))
}

/// A host that may be gone.
#[derive(Debug, Serialize, ToSchema)]
pub struct RetiredView {
    /// Host id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Primary address.
    pub address: Option<String>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Its site.
    pub site: Option<String>,
    /// Down since (RFC 3339).
    pub since: String,
    /// Seconds it was up before that, as far as is known; null if it never
    /// was.
    pub up_seconds: Option<i64>,
    /// Its services.
    pub services: i64,
}

/// The hosts, the longest down first.
#[derive(Debug, Serialize, ToSchema)]
pub struct RetiredList {
    /// Days down until a host is on the list (`hosts.retired_after_days`).
    pub days: i64,
    /// The hosts.
    pub items: Vec<RetiredView>,
}

/// Which hosts.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RetiredRequest {
    /// 1 to 500 of the list.
    pub host_ids: Vec<i64>,
}

fn failed(e: RetiredError) -> ApiError {
    match e {
        RetiredError::NotOnList(_) => ApiError::Conflict(e.to_string()),
        RetiredError::Host(e) => host_error(e),
    }
}

/// Hosts that are down for many days, and not in downtime, paused or behind
/// something that is down.
#[utoipa::path(get, path = "/api/v2/hosts/retired", tag = "hosts",
    responses((status = 200, body = RetiredList), (status = 403, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<RetiredList>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let days = retired::days(&state.settings).await.map_err(ApiError::internal)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut all = sentinel_store::retired::list(&mut conn, days)
        .await
        .map_err(ApiError::internal)?;
    all.retain(|h| caller.access.scope.sees_folder(h.folder_id));
    if !all.is_empty() && !caller.access.can_everywhere(Permission::InventoryEdit) {
        let members = crate::host_groups::HostGroups::membership(&mut conn)
            .await
            .map_err(ApiError::internal)?;
        all.retain(|h| {
            caller
                .access
                .allows_host(Permission::InventoryEdit, h.id, &members)
        });
    }
    let items = all
        .into_iter()
        .map(|h| RetiredView {
            id: h.id,
            name: h.name,
            address: h.address,
            dns_name: h.dns_name,
            site: h.site,
            since: h.since,
            up_seconds: h.up_seconds,
            services: h.services,
        })
        .collect();
    Ok(Json(RetiredList { days, items }))
}

async fn checked(state: &AppState, caller: &Caller, body: &RetiredRequest) -> Result<i64, ApiError> {
    if body.host_ids.is_empty() || body.host_ids.len() > MAX_HOSTS {
        return Err(ApiError::BadRequest(format!("Name 1 to {MAX_HOSTS} hosts.")));
    }
    caller
        .require_on_hosts(&state.store, Permission::InventoryEdit, &body.host_ids)
        .await?;
    retired::days(&state.settings).await.map_err(ApiError::internal)
}

/// Keeps hosts on this list, all or none: they are not offered again until
/// they have been up and are down for as long once more.
#[utoipa::path(post, path = "/api/v2/hosts/retired/keep", tag = "hosts", request_body = RetiredRequest,
    responses((status = 204, description = "Kept"), (status = 404, body = super::ErrorBody),
              (status = 409, description = "One is no longer on the list", body = super::ErrorBody)))]
pub async fn keep(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RetiredRequest>,
) -> Result<StatusCode, ApiError> {
    let days = checked(&state, &caller, &body).await?;
    retired::keep(
        &state.store,
        days,
        &body.host_ids,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes hosts on this list, all or none.
#[utoipa::path(post, path = "/api/v2/hosts/retired/remove", tag = "hosts", request_body = RetiredRequest,
    responses((status = 204, description = "Deleted"), (status = 404, body = super::ErrorBody),
              (status = 409, description = "One is no longer on the list", body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RetiredRequest>,
) -> Result<StatusCode, ApiError> {
    let days = checked(&state, &caller, &body).await?;
    let (actor, origin) = (caller.actor(), caller.origin());
    retired::remove(
        &state.store,
        &caller.access.scope,
        days,
        &body.host_ids,
        &actor,
        &origin,
    )
    .await
    .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}
