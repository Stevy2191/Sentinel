//! `/api/v2/settings`: the server's settings, for the Settings and
//! Authentication pages. Reading needs *Manage settings*; changing also
//! needs a person, not an API token, and some settings an Administrator
//! (`SettingDef::admin_only`). A secret's value is never returned.
//! Developer notes: `v2/docs/dev/configuration.md`.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::accounts::local;
use crate::mail::{Email, MailError};
use crate::settings::{Kind, REGISTRY, SettingDef, SettingsError};

/// The `/api/v2/settings` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).put(change))
        .route("/test-mail", post(test_mail))
}

/// A setting and its value.
#[derive(Debug, Serialize, ToSchema)]
pub struct SettingView {
    /// Key, e.g. `smtp.port`.
    pub key: &'static str,
    /// Its value; always `null` for a secret.
    pub value: Value,
    /// What it is until someone changes it.
    pub default: Value,
    /// A secret (write only).
    pub secret: bool,
    /// Whether a secret has a value. `true` for the others.
    pub set: bool,
    /// Whether you may change it.
    pub editable: bool,
    /// Smallest whole number accepted.
    pub min: Option<i64>,
    /// Largest whole number accepted.
    pub max: Option<i64>,
}

/// Settings to change.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsChange {
    /// New values by key; `null` goes back to the default. All of them are
    /// saved, or none.
    #[schema(value_type = std::collections::HashMap<String, Value>)]
    pub changes: BTreeMap<String, Value>,
}

/// Where to send a test email.
#[derive(Debug, Deserialize, ToSchema)]
pub struct TestMailRequest {
    /// The address.
    pub to: String,
}

async fn all(state: &AppState, caller: &Caller) -> Result<Vec<SettingView>, ApiError> {
    let mut out = Vec::with_capacity(REGISTRY.len());
    for def in REGISTRY {
        let (value, set) = if def.secret {
            let set = state.settings.is_secret_set(def).await;
            (Value::Null, set.map_err(ApiError::internal)?)
        } else {
            (state.settings.get(def).await.map_err(ApiError::internal)?, true)
        };
        let (min, max) = match def.kind {
            Kind::Int { min, max } => (Some(min), Some(max)),
            Kind::Port => (Some(1), Some(65_535)),
            _ => (None, None),
        };
        out.push(SettingView {
            key: def.key,
            value,
            default: (def.default)(),
            secret: def.secret,
            set,
            editable: caller.access.admin || !def.admin_only(),
            min,
            max,
        });
    }
    Ok(out)
}

/// Every server setting.
#[utoipa::path(get, path = "/api/v2/settings", tag = "settings",
    responses((status = 200, body = [SettingView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<SettingView>>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    Ok(Json(all(&state, &caller).await?))
}

/// Changes settings: all of the given ones, or none if one is wrong. The
/// address people use and the mail server need an Administrator. A new
/// mail server needs the mail password again.
#[utoipa::path(put, path = "/api/v2/settings", tag = "settings", request_body = SettingsChange,
    responses((status = 200, body = [SettingView]), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn change(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<SettingsChange>,
) -> Result<Json<Vec<SettingView>>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    caller.require_person()?;
    let mut changes = Vec::with_capacity(body.changes.len());
    for (key, value) in body.changes {
        let def =
            SettingDef::find(&key).ok_or_else(|| field_error(&key, "There is no setting with this name."))?;
        if def.admin_only() && !caller.access.admin {
            return Err(ApiError::Forbidden);
        }
        // Nobody shuts themselves out by a slip.
        if def.key == local::NETWORKS
            && let Some(Ok(all)) = value.as_str().map(local::networks)
            && !local::allows(&all, caller.client.ip)
        {
            let you = caller.client.ip.map(|ip| ip.to_canonical().to_string());
            return Err(field_error(
                &key,
                &format!(
                    "You are at {} yourself, which is in none of these.",
                    you.unwrap_or_else(|| "an unknown address".to_owned())
                ),
            ));
        }
        changes.push((def, value));
    }
    state
        .settings
        .set_many(&changes, &caller.actor(), &caller.origin())
        .await
        .map_err(|e| match e {
            SettingsError::Several(wrong) => {
                ApiError::Validation(wrong.into_iter().map(|(k, why)| (k.to_owned(), why)).collect())
            }
            e => ApiError::internal(e),
        })?;
    if changes.iter().any(|(def, _)| def.key.starts_with("directory.")) {
        state.accounts.directory().wake();
    }
    Ok(Json(all(&state, &caller).await?))
}

/// Sends a test email with the saved mail settings.
#[utoipa::path(post, path = "/api/v2/settings/test-mail", tag = "settings", request_body = TestMailRequest,
    responses((status = 204, description = "The mail server took it"), (status = 403, body = super::ErrorBody),
              (status = 409, description = "It was not sent, and why", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn test_mail(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<TestMailRequest>,
) -> Result<StatusCode, ApiError> {
    if !caller.access.admin {
        return Err(ApiError::Forbidden);
    }
    caller.require_person()?;
    let email = Email {
        to: body.to.trim().to_owned(),
        subject: "Test from Sentinel".to_owned(),
        body: "This is a test. Email from Sentinel works.\n".to_owned(),
        html: None,
        attachments: Vec::new(),
    };
    state.accounts.send_mail(email).await.map_err(|e| match e {
        MailError::BadAddress(_) => field_error("to", "This is not an email address."),
        MailError::Settings(_) => ApiError::internal(e),
        e => ApiError::Conflict(e.to_string()),
    })?;
    Ok(StatusCode::NO_CONTENT)
}
