//! `/api/v2/assistants`: AI assistants for the person they work for: what
//! waits for a yes, and what they did. The assistants themselves talk to
//! `/mcp` (`api::mcp`). Developer notes: `v2/docs/dev/ai-assistants.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::assistants::proposals::{self, ProposalView};
use crate::assistants::{self};

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(read))
        .route("/activity", get(activity))
        .route("/proposals", get(list))
        .route("/proposals/{id}/approve", post(approve))
        .route("/proposals/{id}/reject", post(reject))
}

/// How AI assistants are set up.
#[derive(Debug, Serialize, ToSchema)]
pub struct AssistantsView {
    /// An administrator turned them on.
    pub enabled: bool,
    /// Acknowledging, commenting and checking now go without a yes.
    pub small_actions: bool,
    /// The address for assistants; null while the external address is not
    /// set.
    pub address: Option<String>,
    /// The caller may have API tokens, which an assistant needs.
    pub may_connect: bool,
    /// How many proposals wait for the caller.
    pub waiting: usize,
}

/// Whether AI assistants may connect, and where.
#[utoipa::path(get, path = "/api/v2/assistants", tag = "assistants",
    responses((status = 200, body = AssistantsView), (status = 401, body = super::ErrorBody)))]
pub async fn read(State(state): State<AppState>, caller: Caller) -> Result<Json<AssistantsView>, ApiError> {
    let base = crate::alerts::text_setting(&state.settings, "general.external_url").await;
    Ok(Json(AssistantsView {
        enabled: assistants::enabled(&state.settings)
            .await
            .map_err(ApiError::internal)?,
        small_actions: assistants::small_actions_allowed(&state.settings)
            .await
            .map_err(ApiError::internal)?,
        address: base.map(|b| format!("{b}/mcp")),
        may_connect: caller.access.may_have_tokens(),
        waiting: proposals::list(&state, &caller, true, proposals::MAX_WAITING)
            .await?
            .len(),
    }))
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

/// What the caller's assistants proposed, newest first.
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
/// fails. Only the person the assistant works for, and never a token.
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
    /// `assistant.act`, `assistant.approve`, `assistant.reject` or
    /// `assistant.refused`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// The assistant: the name of its token.
    pub app: String,
    /// What it asked for, or the title of the proposal.
    pub about: String,
}

/// What the caller's assistants did in the last 30 days, newest first; at
/// most 200.
#[utoipa::path(get, path = "/api/v2/assistants/activity", tag = "assistants",
    responses((status = 200, body = [AssistantActivity]), (status = 401, body = super::ErrorBody)))]
pub async fn activity(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<AssistantActivity>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Ok(Json(
        sentinel_store::assistants::activity(&mut conn, caller.user.id, 200)
            .await
            .map_err(ApiError::internal)?
            .into_iter()
            .map(|a| AssistantActivity {
                seq: a.seq,
                at: crate::ingest::rfc3339(a.at),
                action: a.action,
                outcome: a.outcome,
                app: text(&a.detail["app"]),
                about: [&a.detail["request"], &a.detail["title"]]
                    .into_iter()
                    .map(text)
                    .find(|t| !t.is_empty())
                    .unwrap_or_default(),
            })
            .collect(),
    ))
}
