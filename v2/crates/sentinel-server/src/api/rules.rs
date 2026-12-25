//! `/api/v2/rule-sets`, `/api/v2/rules` and `/api/v2/hosts/{id}/rules`
//! (task C5, "Thresholds and settings"). Everyone signed in reads rules and
//! Rule explain; changes need `inventory.edit` everywhere and access to
//! every site, since a rule can reach any host. Developer notes:
//! `v2/docs/dev/rules.md`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value};
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::rules::{RuleConditionInput, RuleError, RuleInput, RuleSetExplain, RuleSetView, RuleView, Rules};

/// The `/api/v2/rule-sets` routes.
pub fn set_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(sets))
        .route("/{set}/rules", get(list).post(create))
        .route("/{set}/order", put(reorder))
}

/// The `/api/v2/rules` routes.
pub fn rule_routes() -> Router<AppState> {
    Router::new().route("/{id}", get(read).put(update).delete(remove))
}

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/rules", get(explain))
}

pub(super) fn rule_error(e: RuleError) -> ApiError {
    match e {
        RuleError::NotFound(_) => ApiError::NotFound(e.to_string()),
        RuleError::Invalid(field, msg) => field_error(field, &msg),
        RuleError::Scoped => ApiError::Forbidden,
        RuleError::Store(e) => ApiError::internal(e),
    }
}

/// A rule's fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RuleRequest {
    /// Conditions (at most 50). Conditions on the same thing are
    /// alternatives; different things must all match. None: every host.
    #[serde(default)]
    pub conditions: Vec<RuleConditionInput>,
    /// Regular expression on the host name (any case, at most 200
    /// characters), such as `^core-sw-`.
    #[serde(default)]
    pub host_name: Option<String>,
    /// Regular expression on the name of a check (any case, at most 200
    /// characters), such as `^CPU`. Only in rule sets about checks
    /// (`checks`). The rule is then for those checks only.
    #[serde(default)]
    pub check_name: Option<String>,
    /// Only checks of these kinds, such as `http`. Only in rule sets about
    /// checks.
    #[serde(default)]
    pub check_types: Vec<String>,
    /// Only checks of ports that are for one of these, such as `uplink`. Only
    /// in rule sets about checks.
    #[serde(default)]
    pub port_roles: Vec<String>,
    /// Setting key to value; keys from the rule set (at least one).
    #[schema(value_type = Object)]
    pub settings: Map<String, Value>,
    /// Turned on (default true).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// When it stops applying (RFC 3339), such as `2027-01-31T17:00:00Z`.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// Why the rule exists (at most 500 characters).
    #[serde(default)]
    pub note: String,
}

fn yes() -> bool {
    true
}

impl From<RuleRequest> for RuleInput {
    fn from(r: RuleRequest) -> Self {
        Self {
            conditions: r.conditions,
            host_name: r.host_name,
            check_name: r.check_name,
            check_types: r.check_types,
            port_roles: r.port_roles,
            settings: r.settings,
            enabled: r.enabled,
            expires_at: r.expires_at,
            note: r.note,
        }
    }
}

/// A new order for a rule set.
#[derive(Debug, Deserialize, ToSchema)]
pub struct OrderRequest {
    /// Every rule id of the set, first first.
    pub ids: Vec<i64>,
}

/// Every rule set, with the settings its rules may give.
#[utoipa::path(get, path = "/api/v2/rule-sets", tag = "rules",
    responses((status = 200, body = [RuleSetView]), (status = 401, body = super::ErrorBody)))]
pub async fn sets(State(state): State<AppState>, _user: Caller) -> Result<Json<Vec<RuleSetView>>, ApiError> {
    Ok(Json(Rules::new(state.store).sets().await.map_err(rule_error)?))
}

/// A rule set's rules, in order, with how many hosts in your scope each
/// matches.
#[utoipa::path(get, path = "/api/v2/rule-sets/{set}/rules", tag = "rules",
    params(("set" = String, Path, description = "Rule set key")),
    responses((status = 200, body = [RuleView]), (status = 404, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    user: Caller,
    Path(set): Path<String>,
) -> Result<Json<Vec<RuleView>>, ApiError> {
    Ok(Json(
        Rules::new(state.store)
            .list(&user.access.scope, &set)
            .await
            .map_err(rule_error)?,
    ))
}

/// Adds a rule at the end of a set.
#[utoipa::path(post, path = "/api/v2/rule-sets/{set}/rules", tag = "rules", request_body = RuleRequest,
    params(("set" = String, Path, description = "Rule set key")),
    responses((status = 201, body = RuleView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    Path(set): Path<String>,
    ApiJson(body): ApiJson<RuleRequest>,
) -> Result<(StatusCode, Json<RuleView>), ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: RuleInput = body.into();
    hold(&state, &user, || Op::CreateRule {
        set: set.clone(),
        input: input.clone(),
    })
    .await?;
    let r = Rules::new(state.store)
        .create(&user.access.scope, &set, &input, &user.actor(), &user.origin())
        .await
        .map_err(rule_error)?;
    Ok((StatusCode::CREATED, Json(r)))
}

/// Puts a set's rules in a new order (first matching rule wins).
#[utoipa::path(put, path = "/api/v2/rule-sets/{set}/order", tag = "rules", request_body = OrderRequest,
    params(("set" = String, Path, description = "Rule set key")),
    responses((status = 200, body = [RuleView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn reorder(
    State(state): State<AppState>,
    user: Caller,
    Path(set): Path<String>,
    ApiJson(body): ApiJson<OrderRequest>,
) -> Result<Json<Vec<RuleView>>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::OrderRules {
        set: set.clone(),
        ids: body.ids.clone(),
    })
    .await?;
    Ok(Json(
        Rules::new(state.store)
            .reorder(&user.access.scope, &set, &body.ids, &user.actor(), &user.origin())
            .await
            .map_err(rule_error)?,
    ))
}

/// One rule.
#[utoipa::path(get, path = "/api/v2/rules/{id}", tag = "rules",
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 200, body = RuleView), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<RuleView>, ApiError> {
    Ok(Json(
        Rules::new(state.store)
            .get(&user.access.scope, id)
            .await
            .map_err(rule_error)?,
    ))
}

/// Changes a rule (the request replaces its conditions and settings; its
/// set and position stay).
#[utoipa::path(put, path = "/api/v2/rules/{id}", tag = "rules", request_body = RuleRequest,
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 200, body = RuleView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RuleRequest>,
) -> Result<Json<RuleView>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: RuleInput = body.into();
    hold(&state, &user, || Op::UpdateRule {
        id,
        input: input.clone(),
    })
    .await?;
    Ok(Json(
        Rules::new(state.store)
            .update(&user.access.scope, id, &input, &user.actor(), &user.origin())
            .await
            .map_err(rule_error)?,
    ))
}

/// Deletes a rule.
#[utoipa::path(delete, path = "/api/v2/rules/{id}", tag = "rules",
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::DeleteRule { id }).await?;
    Rules::new(state.store)
        .delete(&user.access.scope, id, &user.actor(), &user.origin())
        .await
        .map_err(rule_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// What to explain.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExplainParams {
    /// One of the host's checks.
    pub service_id: Option<i64>,
}

/// Rule explain: for every rule set, whether each rule matches the host
/// (and why not), what it gives, and the resulting settings with sources.
/// With `service_id`, the same for one of its checks: only what is about
/// checks, with the levels it is judged by.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/rules", tag = "rules",
    params(("id" = i64, Path, description = "Host id"), ExplainParams),
    responses((status = 200, body = [RuleSetExplain]), (status = 404, body = super::ErrorBody)))]
pub async fn explain(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    Query(p): Query<ExplainParams>,
) -> Result<Json<Vec<RuleSetExplain>>, ApiError> {
    Ok(Json(
        Rules::new(state.store)
            .explain(&user.access.scope, id, p.service_id)
            .await
            .map_err(rule_error)?,
    ))
}
