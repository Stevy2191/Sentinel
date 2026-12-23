//! Triggers: `/api/v2/hosts/{id}/triggers` to list, add and check an
//! expression; `/api/v2/triggers/{id}` to read, edit and remove. Everyone
//! signed in reads the triggers of hosts in their scope; changes need
//! `inventory.edit` on the host. Developer notes: `v2/docs/dev/triggers.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::triggers::{
    CheckAnswer, CheckRequest, TestAnswer, TestRequest, TriggerError, TriggerInput, TriggerView, Triggers,
};

/// The `/api/v2/triggers` routes.
pub fn routes() -> Router<AppState> {
    Router::new().route("/{id}", get(read).put(update).delete(remove))
}

/// The `/api/v2/hosts/{id}/triggers` routes (nested under hosts).
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/triggers", get(list).post(create))
        .route("/{id}/triggers/check", post(check))
        .route("/{id}/triggers/test", post(test))
}

fn trigger_error(e: TriggerError) -> ApiError {
    match e {
        TriggerError::NotFound => ApiError::NotFound(e.to_string()),
        TriggerError::Invalid(fields) => ApiError::Validation(fields),
        TriggerError::NameTaken => ApiError::Conflict(e.to_string()),
        TriggerError::Store(e) => ApiError::internal(e),
    }
}

fn triggers(state: &AppState) -> Triggers {
    Triggers::new(state.store.clone())
}

/// A host's triggers, with their last evaluation.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/triggers", tag = "triggers",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Triggers by name", body = Vec<TriggerView>),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<TriggerView>>, ApiError> {
    Ok(Json(
        triggers(&state)
            .list(&user.access.scope, id)
            .await
            .map_err(trigger_error)?,
    ))
}

/// Adds a trigger to a host.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/triggers", tag = "triggers",
    params(("id" = i64, Path, description = "Host id")),
    request_body = TriggerInput,
    responses(
        (status = 201, description = "The new trigger", body = TriggerView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "The host has a trigger with this name", body = super::ErrorBody),
        (status = 422, description = "Fields need attention (expression mistakes say where)", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<TriggerInput>,
) -> Result<(StatusCode, Json<TriggerView>), ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    let view = triggers(&state)
        .create(&user.access.scope, id, &body, &user.actor(), &user.origin())
        .await
        .map_err(trigger_error)?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Checks an expression while it is typed: the mistake and where it is,
/// and which service each metric would be read from.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/triggers/check", tag = "triggers",
    params(("id" = i64, Path, description = "Host id")),
    request_body = CheckRequest,
    responses(
        (status = 200, description = "The check", body = CheckAnswer),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn check(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CheckRequest>,
) -> Result<Json<CheckAnswer>, ApiError> {
    Ok(Json(
        triggers(&state)
            .check(&user.access.scope, id, &body)
            .await
            .map_err(trigger_error)?,
    ))
}

/// Replays an expression over the last days of recorded data (the
/// expression tester): when it would have fired and cleared.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/triggers/test", tag = "triggers",
    params(("id" = i64, Path, description = "Host id")),
    request_body = TestRequest,
    responses(
        (status = 200, description = "When it would have fired", body = TestAnswer),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 422, description = "The expression or days need attention", body = super::ErrorBody),
    )
)]
pub async fn test(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<TestRequest>,
) -> Result<Json<TestAnswer>, ApiError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default();
    Ok(Json(
        triggers(&state)
            .test(&user.access.scope, id, &body, now)
            .await
            .map_err(trigger_error)?,
    ))
}

/// One trigger.
#[utoipa::path(
    get, path = "/api/v2/triggers/{id}", tag = "triggers",
    params(("id" = i64, Path, description = "Trigger id")),
    responses(
        (status = 200, description = "The trigger", body = TriggerView),
        (status = 404, description = "No such trigger", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<TriggerView>, ApiError> {
    Ok(Json(
        triggers(&state)
            .get(&user.access.scope, id)
            .await
            .map_err(trigger_error)?,
    ))
}

/// Replaces a trigger's fields. Changing the expression, the service or
/// turning it off closes its open problem.
#[utoipa::path(
    put, path = "/api/v2/triggers/{id}", tag = "triggers",
    params(("id" = i64, Path, description = "Trigger id")),
    request_body = TriggerInput,
    responses(
        (status = 200, description = "The trigger", body = TriggerView),
        (status = 404, description = "No such trigger", body = super::ErrorBody),
        (status = 409, description = "The host has a trigger with this name", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<TriggerInput>,
) -> Result<Json<TriggerView>, ApiError> {
    let t = triggers(&state);
    let host = t.host_of(id).await.map_err(trigger_error)?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    Ok(Json(
        t.update(&user.access.scope, id, &body, &user.actor(), &user.origin())
            .await
            .map_err(trigger_error)?,
    ))
}

/// Removes a trigger; its open problem closes.
#[utoipa::path(
    delete, path = "/api/v2/triggers/{id}", tag = "triggers",
    params(("id" = i64, Path, description = "Trigger id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 404, description = "No such trigger", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let t = triggers(&state);
    let host = t.host_of(id).await.map_err(trigger_error)?;
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    t.delete(&user.access.scope, id, &user.actor(), &user.origin())
        .await
        .map_err(trigger_error)?;
    Ok(StatusCode::NO_CONTENT)
}
