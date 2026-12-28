//! `/api/v2/front-panels`: how the ports of a device model are drawn, where
//! someone put it right (phase 3, H5). Everyone reads; changing needs
//! `settings.manage`. Developer notes: `v2/docs/dev/front-panels.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::front_panels as store;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;

/// Models with a front panel of their own.
const MAX_MODELS: i64 = 500;
/// Groups of ports in one.
const MAX_GROUPS: usize = 16;
/// Ports in one.
const MAX_PORTS: u32 = 512;
/// The highest number printed by a port.
const MAX_NUMBER: u32 = 9999;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new().route("/", get(list).put(save).delete(remove))
}

/// What a port takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Connector {
    /// A copper cable.
    Rj45,
    /// A module: SFP, SFP+ and the like.
    Sfp,
}

/// Ports next to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PortGroup {
    /// The first port's number, as printed on the device.
    pub first: u32,
    /// The last port's number.
    pub last: u32,
    /// What they take.
    pub kind: Connector,
    /// Rows, 1 or 2.
    pub rows: u32,
    /// With two rows: the upper row first, then the lower one. Else odd
    /// numbers are above even ones.
    #[serde(default)]
    pub across: bool,
}

/// How a model is drawn.
#[derive(Debug, Serialize, ToSchema)]
pub struct FrontPanel {
    /// The model.
    pub model: String,
    /// From left to right.
    pub groups: Vec<PortGroup>,
    /// Who saved it last.
    pub saved_by: String,
    /// When (Unix seconds).
    pub saved_at: i64,
}

/// How a model is to be drawn.
#[derive(Debug, Deserialize, ToSchema)]
pub struct FrontPanelRequest {
    /// The model, as the device says it. Upper and lower case are the same.
    pub model: String,
    /// From left to right.
    pub groups: Vec<PortGroup>,
}

/// Which model.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ModelParams {
    /// The model.
    pub model: String,
}

/// How models are compared. The web app does the same.
fn key(model: &str) -> String {
    model
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

fn check(groups: &[PortGroup]) -> Result<(), String> {
    if groups.is_empty() || groups.len() > MAX_GROUPS {
        return Err(format!("A front panel has 1 to {MAX_GROUPS} groups."));
    }
    for (n, g) in groups.iter().enumerate().map(|(i, g)| (i + 1, g)) {
        if g.first < 1 || g.last > MAX_NUMBER || g.first > g.last {
            return Err(format!(
                "Group {n}: give the first and the last port, 1 to {MAX_NUMBER}."
            ));
        }
        if !(1..=2).contains(&g.rows) {
            return Err(format!("Group {n}: a group has one or two rows."));
        }
        if let Some(other) = groups[..n - 1]
            .iter()
            .position(|o| o.first <= g.last && g.first <= o.last)
        {
            return Err(format!("Groups {} and {n} have the same port.", other + 1));
        }
    }
    if groups.iter().map(|g| g.last - g.first + 1).sum::<u32>() > MAX_PORTS {
        return Err(format!("A front panel has at most {MAX_PORTS} ports."));
    }
    Ok(())
}

/// The models someone put right.
#[utoipa::path(get, path = "/api/v2/front-panels", tag = "front-panels",
    responses((status = 200, body = [FrontPanel]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, _caller: Caller) -> Result<Json<Vec<FrontPanel>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    store::list(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|p| {
            Ok(FrontPanel {
                model: p.model,
                groups: serde_json::from_value(p.groups.0).map_err(ApiError::internal)?,
                saved_by: p.saved_by,
                saved_at: p.saved_at,
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

/// Saves how every device of a model is drawn.
#[utoipa::path(put, path = "/api/v2/front-panels", tag = "front-panels", request_body = FrontPanelRequest,
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn save(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<FrontPanelRequest>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let (model, key) = (body.model.trim(), key(&body.model));
    if key.is_empty() || key.chars().count() > 200 || key.chars().any(char::is_control) {
        return Err(field_error("model", "Give the model, up to 200 characters."));
    }
    check(&body.groups).map_err(|e| field_error("groups", &e))?;
    let groups = serde_json::to_value(&body.groups).map_err(ApiError::internal)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    if !store::save(&mut tx, (&key, model), &groups, &caller.user.username, MAX_MODELS)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict(format!(
            "There are {MAX_MODELS} front panels already."
        )));
    }
    record(&mut tx, &caller, "front_panel.update", (&key, model)).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Goes back to how Sentinel draws a model by itself.
#[utoipa::path(delete, path = "/api/v2/front-panels", tag = "front-panels", params(ModelParams),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ModelParams>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let key = key(&p.model);
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    if !store::delete(&mut tx, &key).await.map_err(ApiError::internal)? {
        return Err(ApiError::NotFound(
            "No front panel was saved for this model.".to_owned(),
        ));
    }
    record(&mut tx, &caller, "front_panel.delete", (&key, p.model.trim())).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record(
    conn: &mut sqlx::PgConnection,
    caller: &Caller,
    action: &str,
    (key, model): (&str, &str),
) -> Result<(), ApiError> {
    audit::audit(
        conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("front_panel", key)),
            detail: json!({ "model": model }),
        },
    )
    .await
    .map(|_| ())
    .map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(first: u32, last: u32) -> PortGroup {
        PortGroup {
            first,
            last,
            kind: Connector::Rj45,
            rows: 2,
            across: false,
        }
    }

    #[test]
    fn a_port_is_in_one_group() {
        assert!(check(&[group(1, 8), group(9, 9)]).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[group(0, 8)]).is_err());
        assert!(check(&[group(9, 8)]).is_err());
        assert!(check(&[group(1, 600)]).is_err());
        assert!(
            check(&[PortGroup {
                rows: 3,
                ..group(1, 8)
            }])
            .is_err()
        );
        assert_eq!(
            check(&[group(1, 8), group(20, 24), group(5, 12)]),
            Err("Groups 1 and 3 have the same port.".to_owned())
        );
    }

    #[test]
    fn models_are_compared_without_case_and_spaces() {
        assert_eq!(key(" EdgeSwitch  16 XG "), "EDGESWITCH 16 XG");
    }
}
