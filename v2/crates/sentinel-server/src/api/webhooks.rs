//! Webhooks out (phase 2, D11): `/api/v2/webhooks`. Developer notes:
//! `v2/docs/dev/webhooks.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::webhooks as store;
use serde::Deserialize;
use utoipa::IntoParams;

use super::alerts::Queued;
use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::alerts::channels::ChannelError;
use crate::webhooks::{self, DeliveryView, WebhookInput, WebhookKey, WebhookView};

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/webhooks", get(list).post(create))
        .route("/webhooks/{id}", get(read).put(update).delete(remove))
        .route("/webhooks/{id}/key", post(renew_key))
        .route("/webhooks/{id}/test", post(test))
        .route("/webhooks/{id}/deliveries", get(deliveries))
        .route("/webhooks/{id}/deliveries/{delivery}/resend", post(resend))
}

fn error(e: ChannelError) -> ApiError {
    match e {
        ChannelError::NotFound => ApiError::NotFound("The webhook was not found.".to_owned()),
        ChannelError::Invalid(fields) => ApiError::Validation(fields),
        ChannelError::NotNow(why) => ApiError::Conflict(why),
        ChannelError::Secrets(e) => ApiError::internal(e),
        ChannelError::Store(e) => ApiError::internal(e),
    }
}

fn may_see(caller: &Caller) -> Result<(), ApiError> {
    caller.require(Permission::SettingsManage)
}

/// A webhook sends what happens everywhere to an address outside.
fn may_change(caller: &Caller) -> Result<(), ApiError> {
    may_see(caller)?;
    caller.require_recent_mfa()
}

/// Webhooks, by name.
#[utoipa::path(get, path = "/api/v2/webhooks", tag = "webhooks",
    responses((status = 200, body = [WebhookView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<WebhookView>>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = webhooks::list(&mut conn, &state.settings).await;
    all.map(Json).map_err(ApiError::internal)
}

/// One webhook; its address, headers and key are never shown.
#[utoipa::path(get, path = "/api/v2/webhooks/{id}", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id")),
    responses((status = 200, body = WebhookView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<WebhookView>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let one = webhooks::get(&mut conn, &state.settings, id).await;
    one.map(Json).map_err(error)
}

async fn save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    body: &WebhookInput,
) -> Result<(WebhookView, Option<String>), ApiError> {
    may_change(caller)?;
    webhooks::save(
        &state.store,
        &state.settings,
        id,
        body,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(error)
}

/// Makes a webhook (asks for a recent MFA code). The answer holds the key
/// its requests are signed with, which is not shown again.
#[utoipa::path(post, path = "/api/v2/webhooks", tag = "webhooks", request_body = WebhookInput,
    responses((status = 201, body = WebhookKey), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<WebhookInput>,
) -> Result<(StatusCode, Json<WebhookKey>), ApiError> {
    let (webhook, key) = save(&state, &caller, None, &body).await?;
    let key = key.unwrap_or_default();
    Ok((StatusCode::CREATED, Json(WebhookKey { webhook, key })))
}

/// Changes a webhook (asks for a recent MFA code). Its key stays.
#[utoipa::path(put, path = "/api/v2/webhooks/{id}", tag = "webhooks", request_body = WebhookInput,
    params(("id" = i64, Path, description = "Webhook id")),
    responses((status = 200, body = WebhookView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<WebhookInput>,
) -> Result<Json<WebhookView>, ApiError> {
    save(&state, &caller, Some(id), &body).await.map(|(w, _)| Json(w))
}

/// Deletes a webhook with its log (asks for a recent MFA code).
#[utoipa::path(delete, path = "/api/v2/webhooks/{id}", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change(&caller)?;
    webhooks::delete(
        &state.store,
        &state.settings,
        id,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gives a webhook a new key (asks for a recent MFA code). Requests are
/// signed with it from now on.
#[utoipa::path(post, path = "/api/v2/webhooks/{id}/key", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id")),
    responses((status = 200, body = WebhookKey), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn renew_key(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<WebhookKey>, ApiError> {
    may_change(&caller)?;
    let done = webhooks::renew_key(
        &state.store,
        &state.settings,
        id,
        &caller.actor(),
        &caller.origin(),
    )
    .await;
    done.map(Json).map_err(error)
}

/// Sends a test event, also over a webhook that is turned off. The log says
/// what came of it.
#[utoipa::path(post, path = "/api/v2/webhooks/{id}/test", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id")),
    responses((status = 202, body = Queued), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    may_see(&caller)?;
    let id = webhooks::test(&state.store, &state.settings, id, &caller.actor())
        .await
        .map_err(error)?;
    Ok((StatusCode::ACCEPTED, Json(Queued { id })))
}

/// Which deliveries.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct DeliveryParams {
    /// Only those before this id, for the next page.
    pub before: Option<i64>,
    /// Only those that failed for good.
    pub failed: Option<bool>,
    /// Deliveries, 1 to 100 (default 50).
    pub limit: Option<i64>,
}

/// What a webhook was sent, newest first.
#[utoipa::path(get, path = "/api/v2/webhooks/{id}/deliveries", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id"), DeliveryParams),
    responses((status = 200, body = [DeliveryView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn deliveries(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    query: Result<Query<DeliveryParams>, QueryRejection>,
) -> Result<Json<Vec<DeliveryView>>, ApiError> {
    may_see(&caller)?;
    let Query(q) = query.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    webhooks::get(&mut conn, &state.settings, id)
        .await
        .map_err(error)?;
    let limit = q.limit.unwrap_or(50).clamp(1, 100);
    let log = store::log(&mut conn, id, q.before, q.failed.unwrap_or(false), limit)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(log.into_iter().map(DeliveryView::from).collect()))
}

/// Sends a finished delivery once more, with the same `webhook-id`.
#[utoipa::path(post, path = "/api/v2/webhooks/{id}/deliveries/{delivery}/resend", tag = "webhooks",
    params(("id" = i64, Path, description = "Webhook id"), ("delivery" = i64, Path, description = "Delivery id")),
    responses((status = 202, description = "On its way"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn resend(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, delivery)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    may_see(&caller)?;
    webhooks::resend(&state.store, id, delivery)
        .await
        .map_err(error)?;
    Ok(StatusCode::ACCEPTED)
}
