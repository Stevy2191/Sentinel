//! Alerts (phase 2, D1 and D3 to D5): `/api/v2/media` (your own),
//! `/users/{id}/media`, `/alert-channels`, `/alert-actions`, `/alert-templates`,
//! `/delivery-log` and `/problems/{id}/alerts`. Developer notes:
//! `v2/docs/dev/alerts.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_store::alerts::{self as store, LogFilter, Logged};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::alerts::actions::{self, ActionError, ActionInput, ActionView};
use crate::alerts::channels::{self as alert_channels, ChannelDetail, ChannelError, ChannelInput};
use crate::alerts::media::{self, ChannelView, MediaError, MediaInput, MediaView};
use crate::alerts::replay::{self, Replay, ReplayInput};
use crate::alerts::templates::{self, Preview, TemplateError, TemplateInput, Templates};
use crate::alerts::{self, ProblemAlerts};
use crate::csv::Csv;
use crate::mail::Mailer;
use crate::roles::Roles;

/// The most messages in one download.
const MAX_EXPORT: i64 = 100_000;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/media", get(my_media).post(add_my_media))
        .route("/media/{id}", put(change_my_media).delete(remove_my_media))
        .route("/media/{id}/test", post(test_my_media))
        .route("/users/{id}/media", get(user_media).post(add_user_media))
        .route(
            "/users/{id}/media/{media_id}",
            put(change_user_media).delete(remove_user_media),
        )
        .route("/users/{id}/media/{media_id}/test", post(test_user_media))
        .route("/alert-channels", get(channels).post(create_channel))
        .route(
            "/alert-channels/{id}",
            get(channel).put(update_channel).delete(remove_channel),
        )
        .route("/alert-channels/{id}/test", post(test_channel))
        .route("/alert-actions", get(list_actions).post(create_action))
        .route("/alert-actions/replay", post(replay_action))
        .route("/alert-actions/{id}", put(update_action).delete(remove_action))
        .route("/alert-templates", get(list_templates))
        .route(
            "/alert-templates/{event}",
            put(save_template).delete(reset_template),
        )
        .route("/alert-templates/{event}/preview", post(preview_template))
        .route("/delivery-log", get(log))
        .route("/delivery-log.csv", get(log_csv))
        .route("/problems/{id}/alerts", get(problem_alerts))
}

fn media_error(e: MediaError) -> ApiError {
    match e {
        MediaError::NotFound(_) => ApiError::NotFound(e.to_string()),
        MediaError::Invalid(fields) => ApiError::Validation(fields),
        MediaError::NotNow(_) => ApiError::Conflict(e.to_string()),
        MediaError::Store(e) => ApiError::internal(e),
    }
}

/// Whether the caller may change where this person's alerts go. Whoever
/// reads them sees what that person may see, and can acknowledge in their
/// name, so it takes the same as changing their account.
async fn may_change_media(state: &AppState, caller: &Caller, user: i64) -> Result<(), ApiError> {
    super::users::may_change(caller)?;
    Roles::new(state.store.clone())
        .may_change(&caller.access, user)
        .await
        .map_err(super::users::role_error)
}

pub(super) fn channel_error(e: ChannelError) -> ApiError {
    match e {
        ChannelError::NotFound => ApiError::NotFound(e.to_string()),
        ChannelError::Invalid(fields) => ApiError::Validation(fields),
        ChannelError::NotNow(_) => ApiError::Conflict(e.to_string()),
        ChannelError::Secrets(e) => ApiError::internal(e),
        ChannelError::Store(e) => ApiError::internal(e),
    }
}

pub(super) fn action_error(e: ActionError) -> ApiError {
    match e {
        ActionError::NotFound => ApiError::NotFound(e.to_string()),
        ActionError::Invalid(fields) => ApiError::Validation(fields),
        ActionError::NameTaken | ActionError::BuiltIn => ApiError::Conflict(e.to_string()),
        ActionError::Store(e) => ApiError::internal(e),
    }
}

async fn list_media(state: &AppState, user: i64) -> Result<Json<Vec<MediaView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    media::list(&mut conn, user).await.map(Json).map_err(media_error)
}

async fn save_media(
    state: &AppState,
    caller: &Caller,
    user: i64,
    id: Option<i64>,
    body: &MediaInput,
) -> Result<MediaView, ApiError> {
    media::save(
        &state.store,
        &state.settings,
        user,
        id,
        body,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(media_error)
}

async fn remove_media(state: &AppState, caller: &Caller, user: i64, id: i64) -> Result<StatusCode, ApiError> {
    media::delete(&state.store, user, id, &caller.actor(), &caller.origin())
        .await
        .map_err(media_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A message that is on its way.
#[derive(Debug, Serialize, ToSchema)]
pub struct Queued {
    /// Its id in the delivery log, which says what came of it.
    pub id: i64,
}

async fn test_media(
    state: &AppState,
    caller: &Caller,
    user: i64,
    id: i64,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    let id = media::test(
        &state.store,
        &state.settings,
        &Mailer::default(),
        user,
        id,
        &caller.actor(),
    )
    .await
    .map_err(media_error)?;
    Ok((StatusCode::ACCEPTED, Json(Queued { id })))
}

/// How you are reached.
#[utoipa::path(get, path = "/api/v2/media", tag = "alerts",
    responses((status = 200, body = [MediaView]), (status = 401, body = super::ErrorBody)))]
pub async fn my_media(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<MediaView>>, ApiError> {
    list_media(&state, caller.access.user_id).await
}

/// Adds a way to reach you.
#[utoipa::path(post, path = "/api/v2/media", tag = "alerts", request_body = MediaInput,
    responses((status = 201, body = MediaView), (status = 422, body = super::ErrorBody)))]
pub async fn add_my_media(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<MediaInput>,
) -> Result<(StatusCode, Json<MediaView>), ApiError> {
    let m = save_media(&state, &caller, caller.access.user_id, None, &body).await?;
    Ok((StatusCode::CREATED, Json(m)))
}

/// Changes a way to reach you.
#[utoipa::path(put, path = "/api/v2/media/{id}", tag = "alerts", request_body = MediaInput,
    params(("id" = i64, Path, description = "Media id")),
    responses((status = 200, body = MediaView), (status = 404, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn change_my_media(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<MediaInput>,
) -> Result<Json<MediaView>, ApiError> {
    save_media(&state, &caller, caller.access.user_id, Some(id), &body)
        .await
        .map(Json)
}

/// Removes a way to reach you.
#[utoipa::path(delete, path = "/api/v2/media/{id}", tag = "alerts",
    params(("id" = i64, Path, description = "Media id")),
    responses((status = 204), (status = 404, body = super::ErrorBody)))]
pub async fn remove_my_media(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove_media(&state, &caller, caller.access.user_id, id).await
}

/// Sends you a test message.
#[utoipa::path(post, path = "/api/v2/media/{id}/test", tag = "alerts",
    params(("id" = i64, Path, description = "Media id")),
    responses((status = 202, body = Queued), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The channel is not set up, or a test was just sent", body = super::ErrorBody)))]
pub async fn test_my_media(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    test_media(&state, &caller, caller.access.user_id, id).await
}

/// How someone is reached (needs `users.manage`).
#[utoipa::path(get, path = "/api/v2/users/{id}/media", tag = "alerts",
    params(("id" = i64, Path, description = "User id")),
    responses((status = 200, body = [MediaView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn user_media(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<MediaView>>, ApiError> {
    caller.require(Permission::UsersManage)?;
    list_media(&state, id).await
}

/// Adds a way to reach someone.
#[utoipa::path(post, path = "/api/v2/users/{id}/media", tag = "alerts", request_body = MediaInput,
    params(("id" = i64, Path, description = "User id")),
    responses((status = 201, body = MediaView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn add_user_media(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<MediaInput>,
) -> Result<(StatusCode, Json<MediaView>), ApiError> {
    may_change_media(&state, &caller, id).await?;
    let m = save_media(&state, &caller, id, None, &body).await?;
    Ok((StatusCode::CREATED, Json(m)))
}

/// Changes a way to reach someone.
#[utoipa::path(put, path = "/api/v2/users/{id}/media/{media_id}", tag = "alerts", request_body = MediaInput,
    params(("id" = i64, Path, description = "User id"), ("media_id" = i64, Path, description = "Media id")),
    responses((status = 200, body = MediaView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn change_user_media(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, media_id)): Path<(i64, i64)>,
    ApiJson(body): ApiJson<MediaInput>,
) -> Result<Json<MediaView>, ApiError> {
    may_change_media(&state, &caller, id).await?;
    save_media(&state, &caller, id, Some(media_id), &body)
        .await
        .map(Json)
}

/// Removes a way to reach someone.
#[utoipa::path(delete, path = "/api/v2/users/{id}/media/{media_id}", tag = "alerts",
    params(("id" = i64, Path, description = "User id"), ("media_id" = i64, Path, description = "Media id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove_user_media(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, media_id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    may_change_media(&state, &caller, id).await?;
    remove_media(&state, &caller, id, media_id).await
}

/// Sends someone a test message.
#[utoipa::path(post, path = "/api/v2/users/{id}/media/{media_id}/test", tag = "alerts",
    params(("id" = i64, Path, description = "User id"), ("media_id" = i64, Path, description = "Media id")),
    responses((status = 202, body = Queued), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn test_user_media(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, media_id)): Path<(i64, i64)>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    may_change_media(&state, &caller, id).await?;
    test_media(&state, &caller, id, media_id).await
}

/// Ways to reach people, and whether each works.
#[utoipa::path(get, path = "/api/v2/alert-channels", tag = "alerts",
    responses((status = 200, body = [ChannelView]), (status = 401, body = super::ErrorBody)))]
pub async fn channels(
    State(state): State<AppState>,
    _caller: Caller,
) -> Result<Json<Vec<ChannelView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    media::list_channels(&mut conn, &state.settings, &Mailer::default())
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Actions name hosts, folders and people everywhere, and webhooks and the
/// service desk hear of problems everywhere, so someone limited to some sites
/// may not read or change them.
pub(super) fn may_manage(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::SettingsManage)
}

pub(super) fn template_error(e: TemplateError) -> ApiError {
    match e {
        TemplateError::NotFound => ApiError::NotFound(e.to_string()),
        TemplateError::Invalid(field, m) => field_error(field, &m),
        TemplateError::Store(e) => ApiError::internal(e),
    }
}

/// What alerts say: the texts Sentinel comes with, those an administrator
/// changed, and the macros they can use.
#[utoipa::path(get, path = "/api/v2/alert-templates", tag = "alerts",
    responses((status = 200, body = Templates), (status = 403, body = super::ErrorBody)))]
pub async fn list_templates(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Templates>, ApiError> {
    may_manage(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    templates::list(&mut conn)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Changes what alerts say about an event, for every channel or for one. A
/// channel's own text wins.
#[utoipa::path(put, path = "/api/v2/alert-templates/{event}", tag = "alerts", request_body = TemplateInput,
    params(("event" = String, Path, description = "problem, repeat, recovery, acknowledged, worse or comment")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn save_template(
    State(state): State<AppState>,
    caller: Caller,
    Path(event): Path<String>,
    ApiJson(body): ApiJson<TemplateInput>,
) -> Result<StatusCode, ApiError> {
    may_manage(&caller)?;
    hold(&state, &caller, || Op::SaveTemplate {
        event: event.clone(),
        input: body.clone(),
    })
    .await?;
    let (actor, origin) = (caller.actor(), caller.origin());
    templates::save(
        &state.store,
        &event,
        body.channel_id,
        Some(&body),
        &actor,
        &origin,
    )
    .await
    .map_err(template_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which of an event's texts.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TemplateOf {
    /// This channel's; left out: the one for every channel.
    pub channel_id: Option<i64>,
}

/// Goes back to the text Sentinel comes with (or, for one channel, to the
/// one for every channel).
#[utoipa::path(delete, path = "/api/v2/alert-templates/{event}", tag = "alerts",
    params(("event" = String, Path, description = "The event"), TemplateOf),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn reset_template(
    State(state): State<AppState>,
    caller: Caller,
    Path(event): Path<String>,
    of: Result<Query<TemplateOf>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    may_manage(&caller)?;
    let Query(of) = of.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    hold(&state, &caller, || Op::ResetTemplate {
        event: event.clone(),
        channel: of.channel_id,
    })
    .await?;
    let (actor, origin) = (caller.actor(), caller.origin());
    templates::save(&state.store, &event, of.channel_id, None, &actor, &origin)
        .await
        .map_err(template_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Shows a text with an example problem. Nothing is saved or sent.
#[utoipa::path(post, path = "/api/v2/alert-templates/{event}/preview", tag = "alerts", request_body = TemplateInput,
    params(("event" = String, Path, description = "The event")),
    responses((status = 200, body = Preview), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn preview_template(
    caller: Caller,
    Path(event): Path<String>,
    ApiJson(body): ApiJson<TemplateInput>,
) -> Result<Json<Preview>, ApiError> {
    may_manage(&caller)?;
    templates::preview(&event, &body)
        .map(Json)
        .map_err(template_error)
}

/// Channels hold secrets and decide where alerts go.
fn may_change_channels(caller: &Caller) -> Result<(), ApiError> {
    may_manage(caller)?;
    caller.require_person()
}

/// One channel with its settings; secrets are never shown.
#[utoipa::path(get, path = "/api/v2/alert-channels/{id}", tag = "alerts",
    params(("id" = i64, Path, description = "Channel id")),
    responses((status = 200, body = ChannelDetail), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn channel(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ChannelDetail>, ApiError> {
    may_manage(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    alert_channels::get(&mut conn, &state.settings, &Mailer::default(), id)
        .await
        .map(Json)
        .map_err(channel_error)
}

async fn save_channel(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    body: &ChannelInput,
) -> Result<ChannelDetail, ApiError> {
    may_change_channels(caller)?;
    hold(state, caller, || Op::SaveChannel {
        id,
        input: body.clone(),
    })
    .await?;
    alert_channels::save(
        &state.store,
        &state.settings,
        &Mailer::default(),
        id,
        body,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(channel_error)
}

/// Makes a channel (asks for a recent MFA code).
#[utoipa::path(post, path = "/api/v2/alert-channels", tag = "alerts", request_body = ChannelInput,
    responses((status = 201, body = ChannelDetail), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_channel(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ChannelInput>,
) -> Result<(StatusCode, Json<ChannelDetail>), ApiError> {
    let c = save_channel(&state, &caller, None, &body).await?;
    Ok((StatusCode::CREATED, Json(c)))
}

/// Changes a channel (asks for a recent MFA code). The request replaces all
/// of it, except secrets that are left out.
#[utoipa::path(put, path = "/api/v2/alert-channels/{id}", tag = "alerts", request_body = ChannelInput,
    params(("id" = i64, Path, description = "Channel id")),
    responses((status = 200, body = ChannelDetail), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update_channel(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<ChannelInput>,
) -> Result<Json<ChannelDetail>, ApiError> {
    save_channel(&state, &caller, Some(id), &body).await.map(Json)
}

/// Deletes a channel, with the media people made for it (asks for a recent
/// MFA code).
#[utoipa::path(delete, path = "/api/v2/alert-channels/{id}", tag = "alerts",
    params(("id" = i64, Path, description = "Channel id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "It is email, or an action uses it", body = super::ErrorBody)))]
pub async fn remove_channel(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change_channels(&caller)?;
    hold(&state, &caller, || Op::DeleteChannel { id }).await?;
    alert_channels::delete(
        &state.store,
        &state.settings,
        id,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(channel_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where a test goes.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TestInput {
    /// An address for this channel, such as an email address or a topic.
    /// Not needed for a channel that says itself where messages go.
    pub to: Option<String>,
}

/// Sends a test message over a channel, also one that is turned off.
#[utoipa::path(post, path = "/api/v2/alert-channels/{id}/test", tag = "alerts", request_body = TestInput,
    params(("id" = i64, Path, description = "Channel id")),
    responses((status = 202, body = Queued), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "The channel is not set up, or a test was just sent", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn test_channel(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<TestInput>,
) -> Result<(StatusCode, Json<Queued>), ApiError> {
    may_manage(&caller)?;
    let id = alert_channels::test(
        &state.store,
        &state.settings,
        &Mailer::default(),
        id,
        body.to.as_deref(),
        (caller.access.user_id, &caller.actor()),
    )
    .await
    .map_err(channel_error)?;
    Ok((StatusCode::ACCEPTED, Json(Queued { id })))
}

/// Every action: who is told of which problems, and when.
#[utoipa::path(get, path = "/api/v2/alert-actions", tag = "alerts",
    responses((status = 200, body = [ActionView]), (status = 403, body = super::ErrorBody)))]
pub async fn list_actions(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<ActionView>>, ApiError> {
    may_manage(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    actions::list(&mut conn)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Makes an action. It looks at problems from now on.
#[utoipa::path(post, path = "/api/v2/alert-actions", tag = "alerts", request_body = ActionInput,
    responses((status = 201, body = ActionView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_action(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ActionInput>,
) -> Result<(StatusCode, Json<ActionView>), ApiError> {
    may_manage(&caller)?;
    hold(&state, &caller, || Op::SaveAction {
        id: None,
        input: body.clone(),
    })
    .await?;
    let a = actions::save(&state.store, None, &body, &caller.actor(), &caller.origin())
        .await
        .map_err(action_error)?;
    Ok((StatusCode::CREATED, Json(a)))
}

/// Changes an action (the request replaces all of it).
#[utoipa::path(put, path = "/api/v2/alert-actions/{id}", tag = "alerts", request_body = ActionInput,
    params(("id" = i64, Path, description = "Action id")),
    responses((status = 200, body = ActionView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update_action(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<ActionInput>,
) -> Result<Json<ActionView>, ApiError> {
    may_manage(&caller)?;
    hold(&state, &caller, || Op::SaveAction {
        id: Some(id),
        input: body.clone(),
    })
    .await?;
    actions::save(&state.store, Some(id), &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(action_error)
}

/// Shows what an action, saved or not, would have done about a problem:
/// who is told, when, and what stops it. Nothing is saved or sent.
#[utoipa::path(post, path = "/api/v2/alert-actions/replay", tag = "alerts", request_body = ReplayInput,
    responses((status = 200, body = Replay), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn replay_action(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ReplayInput>,
) -> Result<Json<Replay>, ApiError> {
    may_manage(&caller)?;
    let (mailer, now) = (Mailer::default(), crate::health::now());
    let scope = &caller.access.scope;
    replay::replay(&state.store, &state.settings, &mailer, scope, &body, now)
        .await
        .map(Json)
        .map_err(action_error)
}

/// Deletes an action.
#[utoipa::path(delete, path = "/api/v2/alert-actions/{id}", tag = "alerts",
    params(("id" = i64, Path, description = "Action id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn remove_action(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_manage(&caller)?;
    hold(&state, &caller, || Op::DeleteAction { id }).await?;
    actions::delete(&state.store, id, &caller.actor(), &caller.origin())
        .await
        .map_err(action_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which messages.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct LogParams {
    /// `queued`, `sent`, `failed` or `canceled`; all when left out.
    pub state: Option<String>,
    /// Only about this problem.
    pub problem_id: Option<i64>,
    /// Text to find in the host, problem, action, person, address and
    /// channel.
    pub q: Option<String>,
    /// Column to sort by: `at`, `problem`, `action`, `to` or `state`. Without it the newest come first.
    pub sort: Option<String>,
    /// `asc` (default) or `desc`.
    pub dir: Option<String>,
    /// Rows to return, 1 to 500 (default 50).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

/// A message in the delivery log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LogEntry {
    /// Id.
    pub id: i64,
    /// Made (RFC 3339).
    pub at: String,
    /// `problem`, `repeat`, `recovery`, `update` or `test`.
    pub kind: String,
    /// The problem, while it exists.
    pub problem_id: Option<i64>,
    /// What it is or was called; empty for a test.
    pub problem: String,
    /// Its severity then.
    pub severity: Option<String>,
    /// The host's name then.
    pub host: String,
    /// The action's name then.
    pub action: String,
    /// Which of its steps, from 1.
    pub step: Option<i32>,
    /// Who.
    pub recipient: String,
    /// Channel.
    pub channel: String,
    /// Where to.
    pub address: String,
    /// Subject.
    pub subject: String,
    /// `queued`, `sending`, `sent`, `failed` or `canceled`.
    pub state: String,
    /// Tries so far.
    pub attempts: i32,
    /// How many other messages it went out with, as one.
    pub together: i64,
    /// What the last try came to.
    pub answer: Option<String>,
    /// Sent or given up (RFC 3339).
    pub finished_at: Option<String>,
}

impl From<Logged> for LogEntry {
    fn from(l: Logged) -> Self {
        Self {
            id: l.id,
            at: l.at,
            kind: l.kind,
            problem_id: l.problem_id,
            problem: l.problem,
            severity: l.severity,
            host: l.host,
            action: l.action,
            step: l.step,
            recipient: l.recipient,
            channel: l.channel,
            address: l.address,
            subject: l.subject,
            state: l.state,
            attempts: l.attempts,
            together: l.together,
            answer: l.answer,
            finished_at: l.finished_at,
        }
    }
}

/// One page of the delivery log.
#[derive(Debug, Serialize, ToSchema)]
pub struct LogPage {
    /// Newest first, unless sorted otherwise.
    pub items: Vec<LogEntry>,
    /// How many match in all.
    pub total: i64,
}

async fn read_log(
    state: &AppState,
    caller: &Caller,
    params: Result<Query<LogParams>, QueryRejection>,
    export: bool,
) -> Result<LogPage, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let bad = |m: &str| ApiError::BadRequest(m.to_owned());
    let Query(p) = params.map_err(|e| bad(&e.body_text()))?;
    let wanted = p.state.as_deref().filter(|s| !s.is_empty());
    if wanted.is_some_and(|s| !matches!(s, "queued" | "sent" | "failed" | "canceled")) {
        return Err(bad("state must be queued, sent, failed or canceled."));
    }
    let (limit, offset) = if export {
        (MAX_EXPORT, 0)
    } else {
        (p.limit.unwrap_or(50), p.offset.unwrap_or(0))
    };
    if !export && !(1..=500).contains(&limit) || offset < 0 {
        return Err(bad("limit must be 1 to 500, and offset 0 or more."));
    }
    let scope: Option<Vec<i64>> = match &caller.access.scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    };
    let (sort, desc) = super::sorting(p.sort.as_deref(), p.dir.as_deref(), store::LOG_SORTS)?;
    let f = LogFilter {
        sort,
        desc,
        scope: scope.as_deref(),
        state: wanted,
        problem_id: p.problem_id,
        search: p.q.as_deref(),
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (items, total) = store::log(&mut conn, &f, limit, offset)
        .await
        .map_err(ApiError::internal)?;
    Ok(LogPage {
        items: items.into_iter().map(LogEntry::from).collect(),
        total,
    })
}

/// Every message sent, waiting or failed, newest first.
#[utoipa::path(get, path = "/api/v2/delivery-log", tag = "alerts", params(LogParams),
    responses((status = 200, body = LogPage), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn log(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<LogParams>, QueryRejection>,
) -> Result<Json<LogPage>, ApiError> {
    read_log(&state, &caller, params, false).await.map(Json)
}

/// The same as a CSV file (`limit` and `offset` do not count).
#[utoipa::path(get, path = "/api/v2/delivery-log.csv", tag = "alerts", params(LogParams),
    responses((status = 200, description = "A CSV file (UTF-8, with a header line)", body = String, content_type = "text/csv"),
              (status = 403, body = super::ErrorBody)))]
pub async fn log_csv(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<LogParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let page = read_log(&state, &caller, params, true).await?;
    let mut csv = Csv::new(&[
        "Time", "Kind", "Host", "Problem", "Severity", "Action", "Step", "Channel", "Person", "Address",
        "Outcome", "Tries", "Answer",
    ]);
    for e in &page.items {
        csv.row(&[
            &e.at,
            &e.kind,
            &e.host,
            &e.problem,
            e.severity.as_deref().unwrap_or(""),
            &e.action,
            &e.step.map(|s| s.to_string()).unwrap_or_default(),
            &e.channel,
            &e.recipient,
            &e.address,
            &e.state,
            &e.attempts.to_string(),
            e.answer.as_deref().unwrap_or(""),
        ]);
    }
    Ok(csv.download("delivery-log.csv"))
}

/// Who is told of a problem next, and why nobody is for now.
#[utoipa::path(get, path = "/api/v2/problems/{id}/alerts", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses((status = 200, body = ProblemAlerts), (status = 404, body = super::ErrorBody)))]
pub async fn problem_alerts(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ProblemAlerts>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::problems::one(&mut conn, &caller, id).await?;
    alerts::of_problem(&mut conn, id, crate::health::now())
        .await
        .map(Json)
        .map_err(ApiError::internal)
}
