//! `/api/v2/assistants`: AI assistants, for administrators: which there are,
//! what waits for a yes, and what they did. The assistants themselves talk to
//! `/mcp` (`api::mcp`). Developer notes: `v2/docs/dev/ai-assistants.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::assistants::proposals::{self, ProposalView};
use crate::assistants::{self, access, sign_in};

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(read).post(add))
        .route("/sign-in", post(sign_in_allow))
        .route("/sign-in/check", post(sign_in_check))
        .route("/{id}", put(change).delete(remove))
        .route("/{id}/key", post(new_key))
        .route("/activity", get(activity))
        .route("/proposals", get(list))
        .route("/proposals/{id}/approve", post(approve))
        .route("/proposals/{id}/reject", post(reject))
}

/// An assistant.
#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// False: shut out.
    pub enabled: bool,
    /// It may test, and propose changes; else it only looks.
    pub may_propose: bool,
    /// Since when (RFC 3339, UTC).
    pub created_at: String,
    /// When it last asked something (RFC 3339, UTC).
    pub last_seen_at: Option<String>,
    /// From where.
    pub last_seen_ip: Option<String>,
    /// It signs in, such as Claude on the web, and has no key.
    pub signs_in: bool,
}

/// AI assistants.
#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantsView {
    /// Any may connect at all.
    pub enabled: bool,
    /// The address for assistants; null while the external address is not
    /// set.
    pub address: Option<String>,
    /// The address for apps on the internet, such as Claude's; null like
    /// `address`.
    pub internet_address: Option<String>,
    /// How many proposals wait.
    pub waiting: usize,
    /// Which there are, by name.
    pub assistants: Vec<AssistantView>,
}

/// Which AI assistants there are, and where they connect. Administrators
/// only, like everything here.
#[utoipa::path(get, path = "/api/v2/assistants", tag = "assistants",
    responses((status = 200, body = AssistantsView), (status = 403, body = super::ErrorBody)))]
pub async fn read(State(state): State<AppState>, caller: Caller) -> Result<Json<AssistantsView>, ApiError> {
    let at = crate::ingest::rfc3339;
    let all = access::list(&state, &caller).await?;
    let base = crate::alerts::text_setting(&state.settings, "general.external_url").await;
    let outside = crate::alerts::text_setting(&state.settings, sign_in::ADDRESS)
        .await
        .or_else(|| base.clone());
    Ok(Json(AssistantsView {
        enabled: assistants::enabled(&state.settings)
            .await
            .map_err(ApiError::internal)?,
        address: base.map(|b| format!("{b}/mcp")),
        internet_address: outside.map(|b| format!("{b}/mcp")),
        waiting: proposals::list(&state, &caller, true, 100).await?.len(),
        assistants: all
            .into_iter()
            .map(|a| AssistantView {
                id: a.id,
                name: a.name,
                enabled: a.enabled,
                may_propose: a.may_propose,
                created_at: at(a.created_at),
                last_seen_at: a.last_seen_at.map(at),
                last_seen_ip: a.last_seen_ip,
                signs_in: a.signs_in,
            })
            .collect(),
    }))
}

/// A new assistant.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAssistant {
    /// Name, such as `Claude` (1 to 64 characters).
    pub name: String,
    /// It may test, and propose changes; else it only looks (the default).
    #[serde(default)]
    pub may_propose: bool,
}

/// The key of an assistant: the only time it is shown.
#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantKey {
    /// Id of the assistant.
    pub id: i64,
    /// The key. Sentinel keeps only a hash.
    pub key: String,
}

/// Adds an assistant.
#[utoipa::path(post, path = "/api/v2/assistants", tag = "assistants", request_body = NewAssistant,
    responses((status = 201, body = AssistantKey), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<NewAssistant>,
) -> Result<(StatusCode, Json<AssistantKey>), ApiError> {
    let (id, key) = access::add(&state, &caller, &body.name, body.may_propose).await?;
    Ok((StatusCode::CREATED, Json(AssistantKey { id, key })))
}

/// An app that asks to be let in.
#[derive(Debug, Serialize, ToSchema)]
pub struct AppAsks {
    /// What it calls itself.
    pub app: String,
    /// It is a program on this computer; anybody can write one.
    pub here: bool,
    /// The site that gets the answer.
    pub goes_to: String,
    /// Names of the assistants that sign in already. One of these is
    /// connected again.
    pub known: Vec<String>,
    /// Where to go with a no.
    pub no: String,
}

/// Which app asks to be let in, from what is in the address of the page.
#[utoipa::path(post, path = "/api/v2/assistants/sign-in/check", tag = "assistants", request_body = sign_in::Request,
    responses((status = 200, body = AppAsks), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn sign_in_check(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<sign_in::Request>,
) -> Result<Json<AppAsks>, ApiError> {
    let asks = sign_in::asks(&state, &caller, &body).await?;
    let known = access::list(&state, &caller).await?;
    Ok(Json(AppAsks {
        no: asks.no(&body)?,
        app: asks.app,
        here: asks.here,
        goes_to: asks.goes_to,
        known: known.into_iter().filter(|a| a.signs_in).map(|a| a.name).collect(),
    }))
}

/// A yes to an app that asks to be let in.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AllowApp {
    /// What it asks.
    pub request: sign_in::Request,
    /// Name of its assistant (1 to 64 characters).
    pub name: String,
    /// It may test, and propose changes; else it only looks.
    #[serde(default)]
    pub may_propose: bool,
}

/// Where to go next.
#[derive(Debug, Serialize, ToSchema)]
pub struct GoTo {
    /// The address of the app, with what it needs to go on.
    pub location: String,
}

/// Lets an app in: it gets an assistant of its own, and never signs in as
/// the person who says yes.
#[utoipa::path(post, path = "/api/v2/assistants/sign-in", tag = "assistants", request_body = AllowApp,
    responses((status = 200, body = GoTo), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn sign_in_allow(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AllowApp>,
) -> Result<Json<GoTo>, ApiError> {
    let location = sign_in::allow(&state, &caller, &body.request, &body.name, body.may_propose).await?;
    Ok(Json(GoTo { location }))
}

/// What an assistant may do.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssistantChange {
    /// False shuts it out, from its next question on.
    pub enabled: bool,
    /// It may test, and propose changes; else it only looks.
    pub may_propose: bool,
}

/// Lets an assistant in or shuts it out, and says what it may do. Counts at
/// once; what waits of one that may not propose any more is refused.
#[utoipa::path(put, path = "/api/v2/assistants/{id}", tag = "assistants",
    params(("id" = i64, Path, description = "Assistant id")), request_body = AssistantChange,
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn change(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AssistantChange>,
) -> Result<StatusCode, ApiError> {
    access::change(&state, &caller, id, body.enabled, body.may_propose).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Gives an assistant another key. The old one stops working.
#[utoipa::path(post, path = "/api/v2/assistants/{id}/key", tag = "assistants",
    params(("id" = i64, Path, description = "Assistant id")),
    responses((status = 200, body = AssistantKey), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn new_key(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<AssistantKey>, ApiError> {
    let key = access::new_key_for(&state, &caller, id).await?;
    Ok(Json(AssistantKey { id, key }))
}

/// Removes an assistant. What it did stays in the audit log.
#[utoipa::path(delete, path = "/api/v2/assistants/{id}", tag = "assistants",
    params(("id" = i64, Path, description = "Assistant id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    access::remove(&state, &caller, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which proposals.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProposalParams {
    /// Only those that wait.
    pub waiting: Option<bool>,
    /// At most this many, 1 to 100 (50).
    pub limit: Option<i64>,
}

/// What the assistants proposed, newest first.
#[utoipa::path(get, path = "/api/v2/assistants/proposals", tag = "assistants", params(ProposalParams),
    responses((status = 200, body = [ProposalView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ProposalParams>, QueryRejection>,
) -> Result<Json<Vec<ProposalView>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let limit = p.limit.unwrap_or(50).clamp(1, 100);
    proposals::list(&state, &caller, p.waiting.unwrap_or(false), limit)
        .await
        .map(Json)
}

/// Says yes to a proposal: its steps run now, as the caller, until one
/// fails. Only an administrator in a browser, and never a token.
#[utoipa::path(post, path = "/api/v2/assistants/proposals/{id}/approve", tag = "assistants",
    params(("id" = i64, Path, description = "Proposal id")),
    responses((status = 200, description = "How it went; `state` is `done` or `failed`", body = ProposalView),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "It does not wait any more, or what it changes changed since",
               body = super::ErrorBody)))]
pub async fn approve(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ProposalView>, ApiError> {
    proposals::approve(&state, &caller, id).await.map(Json)
}

/// Why not.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RejectRequest {
    /// A word for the assistant, at most 1,000 characters.
    #[serde(default)]
    pub answer: Option<String>,
}

/// Says no to a proposal.
#[utoipa::path(post, path = "/api/v2/assistants/proposals/{id}/reject", tag = "assistants",
    params(("id" = i64, Path, description = "Proposal id")), request_body = RejectRequest,
    responses((status = 200, body = ProposalView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn reject(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RejectRequest>,
) -> Result<Json<ProposalView>, ApiError> {
    proposals::reject(&state, &caller, id, body.answer.as_deref())
        .await
        .map(Json)
}

/// Something an assistant did.
#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantActivity {
    /// Position in the audit log.
    pub seq: i64,
    /// When (RFC 3339, UTC).
    pub at: String,
    /// `assistant.read`, `assistant.test`, `assistant.propose`,
    /// `assistant.withdraw`, `assistant.approve`, `assistant.reject` or
    /// `assistant.refused`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// The assistant.
    pub app: String,
    /// Who did it: the assistant, or the person who decided.
    pub by: String,
    /// What it asked for, or the title of the proposal.
    pub about: String,
}

/// What the assistants did in the last 30 days, newest first; at
/// most 200.
#[utoipa::path(get, path = "/api/v2/assistants/activity", tag = "assistants",
    responses((status = 200, body = [AssistantActivity]), (status = 401, body = super::ErrorBody)))]
pub async fn activity(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<AssistantActivity>>, ApiError> {
    access::require(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Ok(Json(
        sentinel_store::assistants::activity(&mut conn, 200)
            .await
            .map_err(ApiError::internal)?
            .into_iter()
            .map(|a| AssistantActivity {
                seq: a.seq,
                at: crate::ingest::rfc3339(a.at),
                action: a.action,
                outcome: a.outcome,
                app: text(&a.detail["app"]),
                by: a.actor,
                about: [&a.detail["request"], &a.detail["title"]]
                    .into_iter()
                    .map(text)
                    .find(|t| !t.is_empty())
                    .unwrap_or_default(),
            })
            .collect(),
    ))
}
