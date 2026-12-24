//! `/api/v2/time-periods` (phase 2, A3). Everyone signed in reads them
//! (people choose one for their own media); changes need
//! `settings.manage`. Developer notes:
//! `v2/docs/dev/time-periods-and-groups.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::time_periods::{TimePeriodError, TimePeriodInput, TimePeriodView, TimePeriods};

/// The `/api/v2/time-periods` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", put(update).delete(remove))
}

pub(super) fn failed(e: TimePeriodError) -> ApiError {
    match e {
        TimePeriodError::NotFound => ApiError::NotFound(e.to_string()),
        TimePeriodError::Invalid(field, m) => field_error(field, &m),
        TimePeriodError::NameTaken
        | TimePeriodError::Always
        | TimePeriodError::BuiltIn
        | TimePeriodError::InUse => ApiError::Conflict(e.to_string()),
        TimePeriodError::Store(e) => ApiError::internal(e),
    }
}

fn service(state: &AppState) -> TimePeriods<'_> {
    TimePeriods {
        store: &state.store,
        now: crate::health::now(),
    }
}

/// Every time period, the built-in ones first.
#[utoipa::path(get, path = "/api/v2/time-periods", tag = "time-periods",
    responses((status = 200, body = [TimePeriodView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    _caller: Caller,
) -> Result<Json<Vec<TimePeriodView>>, ApiError> {
    service(&state).list().await.map(Json).map_err(failed)
}

/// Makes a time period.
#[utoipa::path(post, path = "/api/v2/time-periods", tag = "time-periods", request_body = TimePeriodInput,
    responses((status = 201, body = TimePeriodView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<TimePeriodInput>,
) -> Result<(StatusCode, Json<TimePeriodView>), ApiError> {
    caller.require(Permission::SettingsManage)?;
    hold(&state, &caller, || Op::SaveTimePeriod {
        id: None,
        input: body.clone(),
    })
    .await?;
    let p = service(&state)
        .save(None, &body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(p)))
}

/// Changes a time period (the request replaces all of it). Always cannot be
/// changed.
#[utoipa::path(put, path = "/api/v2/time-periods/{id}", tag = "time-periods", request_body = TimePeriodInput,
    params(("id" = i64, Path, description = "Time period id")),
    responses((status = 200, body = TimePeriodView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<TimePeriodInput>,
) -> Result<Json<TimePeriodView>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    hold(&state, &caller, || Op::SaveTimePeriod {
        id: Some(id),
        input: body.clone(),
    })
    .await?;
    service(&state)
        .save(Some(id), &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Deletes a time period that is not in use.
#[utoipa::path(delete, path = "/api/v2/time-periods/{id}", tag = "time-periods",
    params(("id" = i64, Path, description = "Time period id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    hold(&state, &caller, || Op::DeleteTimePeriod { id }).await?;
    service(&state)
        .delete(id, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}
