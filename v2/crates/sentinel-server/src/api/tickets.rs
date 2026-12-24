//! The service desk (phase 2, D13): `/api/v2/ticketing`. Developer notes:
//! `v2/docs/dev/ticketing.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::tickets::{
    Choice, ConnectInput, DeskError, DeskInput, DeskView, TestInput, TestTicket, Tickets, UsedFields,
};

/// Routes nested under `/api/v2/ticketing`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(read).put(save).delete(disconnect))
        .route("/connect", post(connect))
        .route("/test", post(test))
        .route("/organizations", get(organizations))
        .route("/departments", get(departments))
        .route("/departments/{id}/people", get(people))
        .route("/departments/{id}/fields", get(fields))
}

fn error(e: DeskError) -> ApiError {
    match e {
        DeskError::Invalid(fields) => ApiError::Validation(fields),
        DeskError::NotNow(why) => ApiError::Conflict(why),
        DeskError::Desk(e) => ApiError::Conflict(e.message),
        DeskError::Secrets(e) => ApiError::internal(e),
        DeskError::Store(e) => ApiError::internal(e),
    }
}

fn service(state: &AppState, caller: &Caller) -> Result<Tickets, ApiError> {
    super::alerts::may_manage(caller)?;
    let out = Outbound::new(ExactNames).map_err(ApiError::internal)?;
    Ok(Tickets::new(state.store.clone(), state.settings.clone(), out))
}

/// Tickets tell an outside system what happens everywhere.
fn may_change(state: &AppState, caller: &Caller) -> Result<Tickets, ApiError> {
    let service = service(state, caller)?;
    caller.require_recent_mfa()?;
    Ok(service)
}

/// The connection to Zoho Desk; its secrets are never shown.
#[utoipa::path(get, path = "/api/v2/ticketing", tag = "ticketing",
    responses((status = 200, body = DeskView), (status = 403, body = super::ErrorBody)))]
pub async fn read(State(state): State<AppState>, caller: Caller) -> Result<Json<DeskView>, ApiError> {
    let view = service(&state, &caller)?.read().await;
    view.map(Json).map_err(ApiError::internal)
}

/// Connects Zoho Desk with a Self Client and its one-time code (asks for a
/// recent MFA code).
#[utoipa::path(post, path = "/api/v2/ticketing/connect", tag = "ticketing", request_body = ConnectInput,
    responses((status = 200, body = DeskView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Zoho refused", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn connect(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ConnectInput>,
) -> Result<Json<DeskView>, ApiError> {
    let service = may_change(&state, &caller)?;
    let view = service.connect(&body, &caller.actor(), &caller.origin()).await;
    view.map(Json).map_err(error)
}

/// Changes where tickets go and when they close (asks for a recent MFA
/// code).
#[utoipa::path(put, path = "/api/v2/ticketing", tag = "ticketing", request_body = DeskInput,
    responses((status = 200, body = DeskView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Not connected", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn save(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<DeskInput>,
) -> Result<Json<DeskView>, ApiError> {
    let service = may_change(&state, &caller)?;
    let view = service.save(&body, &caller.actor(), &caller.origin()).await;
    view.map(Json).map_err(error)
}

/// Forgets the sign-in (asks for a recent MFA code). Tickets stay as they
/// are, and so do the settings.
#[utoipa::path(delete, path = "/api/v2/ticketing", tag = "ticketing",
    responses((status = 204), (status = 403, body = super::ErrorBody)))]
pub async fn disconnect(State(state): State<AppState>, caller: Caller) -> Result<StatusCode, ApiError> {
    let service = may_change(&state, &caller)?;
    let done = service.disconnect(&caller.actor(), &caller.origin()).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// Opens a real ticket whose title begins with "[Sentinel test]", comments
/// on it and closes it (asks for a recent MFA code).
#[utoipa::path(post, path = "/api/v2/ticketing/test", tag = "ticketing", request_body = TestInput,
    responses((status = 200, body = TestTicket), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Zoho refused, or it is not set up", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<TestInput>,
) -> Result<Json<TestTicket>, ApiError> {
    let service = may_change(&state, &caller)?;
    let ticket = service.test(&body, &caller.actor()).await;
    ticket.map(Json).map_err(error)
}

/// The organizations of the connected account.
#[utoipa::path(get, path = "/api/v2/ticketing/organizations", tag = "ticketing",
    responses((status = 200, body = [Choice]), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn organizations(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Choice>>, ApiError> {
    let all = service(&state, &caller)?.organizations().await;
    all.map(Json).map_err(error)
}

/// The departments a ticket can go to.
#[utoipa::path(get, path = "/api/v2/ticketing/departments", tag = "ticketing",
    responses((status = 200, body = [Choice]), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn departments(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Choice>>, ApiError> {
    let all = service(&state, &caller)?.departments().await;
    all.map(Json).map_err(error)
}

/// The people of a department who can have a ticket.
#[utoipa::path(get, path = "/api/v2/ticketing/departments/{id}/people", tag = "ticketing",
    params(("id" = String, Path, description = "Department id at the desk")),
    responses((status = 200, body = [Choice]), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn people(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Vec<Choice>>, ApiError> {
    let all = service(&state, &caller)?.people(&id).await;
    all.map(Json).map_err(error)
}

/// The fields people fill in on the tickets of a department, and with what,
/// from its newest tickets.
#[utoipa::path(get, path = "/api/v2/ticketing/departments/{id}/fields", tag = "ticketing",
    params(("id" = String, Path, description = "Department id at the desk")),
    responses((status = 200, body = UsedFields), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn fields(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<UsedFields>, ApiError> {
    let all = service(&state, &caller)?.fields(&id).await;
    all.map(Json).map_err(error)
}
