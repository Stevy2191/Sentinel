//! Services (the checks on a host): `/api/v2/hosts/{id}/services` to list
//! and add, `/api/v2/services/{id}` to read, edit, pause and remove.
//! Everyone signed in reads the services of hosts in their scope; changes
//! need `inventory.edit` on the host. Developer notes: `v2/docs/dev/services.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};

use super::auth::Caller;
use super::hosts::StateRequest;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::dependencies::{DependenciesRequest, DependenciesView, DependencyError};
use crate::help::ServiceRunbook;
use crate::services::{PushToken, ServiceError, ServiceInput, ServiceUpdate, ServiceView, Services};

/// The `/api/v2/services` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/{id}", get(read).put(update).delete(remove))
        .route("/{id}/state", post(set_state))
        .route("/{id}/push-token", post(new_push_token))
        .route("/{id}/dependencies", get(dependencies).put(set_dependencies))
        .route("/{id}/runbook", get(runbook).put(set_runbook))
}

/// The `/api/v2/hosts/{id}/services` routes (nested under hosts).
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/services", get(list).post(create))
}

pub(super) fn service_error(e: ServiceError) -> ApiError {
    match e {
        ServiceError::NotFound => ApiError::NotFound(e.to_string()),
        ServiceError::Invalid(fields) => ApiError::Validation(fields),
        ServiceError::NameTaken
        | ServiceError::FromField
        | ServiceError::FromGroup
        | ServiceError::FromMoved
        | ServiceError::FromConfig
        | ServiceError::FromAgent
        | ServiceError::Needed => ApiError::Conflict(e.to_string()),
        ServiceError::Sealing(_) => ApiError::internal(e),
        ServiceError::Store(e) => ApiError::internal(e),
    }
}

fn dependency_error(e: DependencyError) -> ApiError {
    match e {
        DependencyError::NotFound => ApiError::NotFound(e.to_string()),
        DependencyError::Invalid(msg) => super::auth::field_error("depends_on", &msg),
        DependencyError::Store(e) => ApiError::internal(e),
    }
}

/// What a service depends on, and what depends on it.
#[utoipa::path(
    get, path = "/api/v2/services/{id}/dependencies", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 200, description = "Dependencies", body = DependenciesView),
        (status = 404, description = "No such service", body = super::ErrorBody),
    )
)]
pub async fn dependencies(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<DependenciesView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    crate::dependencies::get(&mut conn, &caller.access.scope, id)
        .await
        .map(Json)
        .map_err(dependency_error)
}

/// Sets what a service depends on. While one of those is CRITICAL, nobody
/// is told about problems of this service.
#[utoipa::path(
    put, path = "/api/v2/services/{id}/dependencies", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = DependenciesRequest,
    responses(
        (status = 200, description = "Dependencies", body = DependenciesView),
        (status = 403, description = "Needs inventory.edit on the service's host", body = super::ErrorBody),
        (status = 404, description = "No such service", body = super::ErrorBody),
        (status = 422, description = "A service was not found, or would depend on itself", body = super::ErrorBody),
    )
)]
pub async fn set_dependencies(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<DependenciesRequest>,
) -> Result<Json<DependenciesView>, ApiError> {
    let host = host_of(&state, id).await?;
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    crate::dependencies::set(
        &state.store,
        &caller.access.scope,
        id,
        &body.depends_on,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map(Json)
    .map_err(dependency_error)
}

/// The Help article that says what to do when a service fails.
#[utoipa::path(
    get, path = "/api/v2/services/{id}/runbook", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 200, description = "Its runbook, if there is one", body = ServiceRunbook),
        (status = 404, description = "No such service", body = super::ErrorBody),
    )
)]
pub async fn runbook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ServiceRunbook>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    // Answers "not found" outside the caller's scope.
    crate::dependencies::get(&mut conn, &caller.access.scope, id)
        .await
        .map_err(dependency_error)?;
    let host = host_of(&state, id).await?;
    crate::help::runbook(&mut conn, host, Some(id))
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Which article.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct RunbookRequest {
    /// One of your own articles (`our-...`); `null`: the one its host has.
    pub runbook: Option<String>,
}

/// Gives a service a runbook of its own.
#[utoipa::path(
    put, path = "/api/v2/services/{id}/runbook", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = RunbookRequest,
    responses(
        (status = 204, description = "Done"),
        (status = 403, description = "Needs inventory.edit on the service's host", body = super::ErrorBody),
        (status = 404, description = "No such service", body = super::ErrorBody),
        (status = 422, description = "No such article", body = super::ErrorBody),
    )
)]
pub async fn set_runbook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RunbookRequest>,
) -> Result<StatusCode, ApiError> {
    let host = host_of(&state, id).await?;
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    crate::help::set_service_runbook(
        &state.store,
        id,
        body.runbook.as_deref(),
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(super::help::help_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn host_of(state: &AppState, id: i64) -> Result<i64, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::services::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .map(|s| s.host_id)
        .ok_or_else(|| ApiError::NotFound("The service was not found.".to_owned()))
}

/// Pick up the change now rather than at the next reload.
pub(super) async fn nudge(state: &AppState) {
    if let Some(checks) = &state.checks {
        checks.reload().await;
    }
}

/// A host's services, with their latest results.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/services", tag = "services",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Services by name", body = Vec<ServiceView>),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<ServiceView>>, ApiError> {
    Ok(Json(
        Services::new(state.store.clone(), state.settings.key_ring())
            .list(&user.access.scope, id)
            .await
            .map_err(service_error)?,
    ))
}

/// Adds a check to a host.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/services", tag = "services",
    params(("id" = i64, Path, description = "Host id")),
    request_body = ServiceInput,
    responses(
        (status = 201, description = "The new service", body = ServiceView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "The host has a service with this name", body = super::ErrorBody),
        (status = 422, description = "Fields need attention (settings as params.<key>)", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(mut body): ApiJson<ServiceInput>,
) -> Result<(StatusCode, Json<ServiceView>), ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    name_to_number(&state, &mut body.params).await?;
    let view = Services::new(state.store.clone(), state.settings.key_ring())
        .create(&user.access.scope, id, &body, &user.actor(), &user.origin())
        .await
        .map_err(service_error)?;
    nudge(&state).await;
    Ok((StatusCode::CREATED, Json(view)))
}

/// One service.
#[utoipa::path(
    get, path = "/api/v2/services/{id}", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 200, description = "The service", body = ServiceView),
        (status = 404, description = "No such service", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ServiceView>, ApiError> {
    Ok(Json(
        Services::new(state.store.clone(), state.settings.key_ring())
            .get(&user.access.scope, id)
            .await
            .map_err(service_error)?,
    ))
}

/// A value of a device can be given by its name in a MIB; its number is
/// kept. A name nobody knows stays, and the settings are refused. So is what
/// a MIB calls a password: what a check reads is kept.
async fn name_to_number(state: &AppState, params: &mut serde_json::Value) -> Result<(), ApiError> {
    use crate::devices::single;
    if params.get("part").and_then(|p| p.as_str()) != Some(single::VALUE) {
        return Ok(());
    }
    let Some(at) = params.get("oid").and_then(|o| o.as_str()) else {
        return Ok(());
    };
    let library = match crate::mibs::current(&state.store).await {
        Ok(l) => l,
        // A number needs no MIB files.
        Err(_) if single::numbers(at).is_some() => return Ok(()),
        Err(e) => return Err(super::mibs::failed(e)),
    };
    if let Some(oid) = super::mibs::number(&library, at) {
        if crate::mibs::secret(&library, &oid) {
            return Err(super::auth::field_error(
                "oid",
                "This may be a password, so Sentinel does not show it.",
            ));
        }
        let oid: Vec<String> = oid.iter().map(ToString::to_string).collect();
        params["oid"] = serde_json::Value::from(oid.join("."));
    }
    Ok(())
}

/// Renames a service or replaces its settings.
#[utoipa::path(
    put, path = "/api/v2/services/{id}", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = ServiceUpdate,
    responses(
        (status = 200, description = "The service", body = ServiceView),
        (status = 404, description = "No such service", body = super::ErrorBody),
        (status = 409, description = "The host has a service with this name", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(mut body): ApiJson<ServiceUpdate>,
) -> Result<Json<ServiceView>, ApiError> {
    let host = host_of(&state, id).await?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    name_to_number(&state, &mut body.params).await?;
    let view = Services::new(state.store.clone(), state.settings.key_ring())
        .update(&user.access.scope, id, &body, &user.actor(), &user.origin())
        .await
        .map_err(service_error)?;
    nudge(&state).await;
    Ok(Json(view))
}

/// Enables, disables or pauses a service.
#[utoipa::path(
    post, path = "/api/v2/services/{id}/state", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    request_body = StateRequest,
    responses(
        (status = 200, description = "The service in its new state", body = ServiceView),
        (status = 404, description = "No such service", body = super::ErrorBody),
        (status = 422, description = "Note too long", body = super::ErrorBody),
    )
)]
pub async fn set_state(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<StateRequest>,
) -> Result<Json<ServiceView>, ApiError> {
    let host = host_of(&state, id).await?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    let view = Services::new(state.store.clone(), state.settings.key_ring())
        .set_state(
            &user.access.scope,
            id,
            body.state,
            &body.note,
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(service_error)?;
    nudge(&state).await;
    Ok(Json(view))
}

/// Replaces a push check's URL token. The old URL stops working at once;
/// the new token is shown only in this answer.
#[utoipa::path(
    post, path = "/api/v2/services/{id}/push-token", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 200, description = "The new token and path", body = PushToken),
        (status = 404, description = "No such service", body = super::ErrorBody),
        (status = 422, description = "Not a push check", body = super::ErrorBody),
    )
)]
pub async fn new_push_token(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<PushToken>, ApiError> {
    let host = host_of(&state, id).await?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    Ok(Json(
        Services::new(state.store.clone(), state.settings.key_ring())
            .new_push_token(&user.access.scope, id, &user.actor(), &user.origin())
            .await
            .map_err(service_error)?,
    ))
}

/// Removes a service.
#[utoipa::path(
    delete, path = "/api/v2/services/{id}", tag = "services",
    params(("id" = i64, Path, description = "Service id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 404, description = "No such service", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let host = host_of(&state, id).await?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    Services::new(state.store.clone(), state.settings.key_ring())
        .delete(&user.access.scope, id, &user.actor(), &user.origin())
        .await
        .map_err(service_error)?;
    nudge(&state).await;
    Ok(StatusCode::NO_CONTENT)
}
