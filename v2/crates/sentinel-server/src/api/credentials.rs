//! Sign-ins for devices (phase 3, B1): `/api/v2/credentials`. Developer
//! notes: `v2/docs/dev/credentials.md`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_snmp::Limits;
use sentinel_ssh::Limits as SshLimits;
use sentinel_store::audit::{AuditEvent, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::credentials::{
    self, At, CredentialChoice, CredentialError, CredentialInput, CredentialView, SignIn, Use,
};
use crate::rules::Evaluator;
use crate::ssh;

/// Tries at once, for everyone together.
static TRIES: Semaphore = Semaphore::const_new(4);

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/credentials", get(list).post(create))
        .route("/credentials/choices", get(choices))
        .route("/credentials/test", post(test))
        .route("/credentials/{id}", get(read).put(update).delete(remove))
}

pub(super) fn error(e: CredentialError) -> ApiError {
    match e {
        CredentialError::NotFound => ApiError::NotFound(e.to_string()),
        CredentialError::Invalid(fields) => ApiError::Validation(fields),
        CredentialError::NotNow(why) => ApiError::Conflict(why),
        CredentialError::Secrets(e) => ApiError::internal(e),
        CredentialError::Store(e) => ApiError::internal(e),
    }
}

fn may_see(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::CredentialsManage)
}

/// Whoever says where a credential is sent could have it sent to themselves.
fn may_change(caller: &Caller) -> Result<(), ApiError> {
    may_see(caller)?;
    caller.require_person()
}

/// Credentials, by name, without their secrets.
#[utoipa::path(get, path = "/api/v2/credentials", tag = "credentials",
    responses((status = 200, body = [CredentialView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<CredentialView>>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = credentials::list(&mut conn, &state.settings).await;
    all.map(Json).map_err(ApiError::internal)
}

/// Where to choose for: one of the two, or neither for a rule.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct ChoiceParams {
    /// The hosts of this folder.
    pub folder_id: Option<i64>,
    /// This host.
    pub host_id: Option<i64>,
    /// `snmp` (default) for the setting `snmp.credentials`, `ssh` for
    /// `ssh.credentials`.
    #[serde(rename = "for")]
    pub to: Use,
}

/// Credentials to choose from in the settings `snmp.credentials` and
/// `ssh.credentials`, by name, for people who may change hosts.
#[utoipa::path(get, path = "/api/v2/credentials/choices", tag = "credentials", params(ChoiceParams),
    responses((status = 200, body = [CredentialChoice]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn choices(
    State(state): State<AppState>,
    caller: Caller,
    query: Result<Query<ChoiceParams>, QueryRejection>,
) -> Result<Json<Vec<CredentialChoice>>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let Query(q) = query.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let scope = &caller.access.scope;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let at = match (q.host_id, q.folder_id) {
        (Some(_), Some(_)) => {
            return Err(ApiError::BadRequest(
                "Ask about a folder or a host, not both.".to_owned(),
            ));
        }
        (Some(id), None) => {
            sentinel_store::hosts::get(&mut conn, id, false)
                .await
                .map_err(ApiError::internal)?
                .filter(|h| scope.sees_folder(h.folder_id))
                .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
            At::Host(id)
        }
        (None, Some(id)) => {
            sentinel_store::folders::get(&mut conn, id)
                .await
                .map_err(ApiError::internal)?
                .filter(|f| scope.sees_folder(f.id))
                .ok_or_else(|| ApiError::NotFound("The folder was not found.".to_owned()))?;
            At::Folder(id)
        }
        (None, None) => At::Anywhere,
    };
    let all = credentials::choices(&mut conn, scope, at, q.to).await;
    all.map(Json).map_err(ApiError::internal)
}

/// One credential, without its secrets.
#[utoipa::path(get, path = "/api/v2/credentials/{id}", tag = "credentials",
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 200, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<CredentialView>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let one = credentials::get(&mut conn, &state.settings, id).await;
    one.map(Json).map_err(error)
}

async fn save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    body: &CredentialInput,
) -> Result<CredentialView, ApiError> {
    may_change(caller)?;
    credentials::save(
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

/// Makes a credential (asks for a recent MFA code).
#[utoipa::path(post, path = "/api/v2/credentials", tag = "credentials", request_body = CredentialInput,
    responses((status = 201, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<CredentialInput>,
) -> Result<(StatusCode, Json<CredentialView>), ApiError> {
    let made = save(&state, &caller, None, &body).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes a credential (asks for a recent MFA code). Secrets that are left
/// out stay.
#[utoipa::path(put, path = "/api/v2/credentials/{id}", tag = "credentials", request_body = CredentialInput,
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 200, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CredentialInput>,
) -> Result<Json<CredentialView>, ApiError> {
    save(&state, &caller, Some(id), &body).await.map(Json)
}

/// Deletes a credential that nothing uses (asks for a recent MFA code).
#[utoipa::path(delete, path = "/api/v2/credentials/{id}", tag = "credentials",
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "It is still used; the message says where", body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change(&caller)?;
    credentials::delete(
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

/// What to try on which host.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CredentialTestInput)]
pub struct TestInput {
    /// The host. It must be in a place where the credential may be used.
    pub host_id: i64,
    /// A saved credential.
    #[serde(default)]
    pub credential_id: Option<i64>,
    /// One that is not saved yet, or `credential_id` with changes: secrets
    /// that are left out are the saved ones. Asks for a recent MFA code, as
    /// saving does. It needs no name.
    #[serde(default)]
    pub credential: Option<CredentialInput>,
}

/// How a try went.
#[derive(Debug, Serialize, ToSchema)]
pub struct TestReply {
    /// The device accepted it.
    pub ok: bool,
    /// What happened, in words.
    pub message: String,
    /// The address that was asked.
    pub address: String,
    /// How long the answer took (ms).
    pub time_ms: Option<f64>,
    /// The name the device has set.
    pub name: Option<String>,
    /// What it says it is.
    pub description: Option<String>,
}

type Told = Result<(Duration, Option<String>, Option<String>), String>;

/// Signs in to a device and out again. Its prompt has its name.
async fn sign_in(
    state: &AppState,
    host: i64,
    to: SocketAddr,
    login: &sentinel_ssh::Login,
) -> Result<Told, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let eval = Evaluator::load(&mut conn).await.map_err(ApiError::internal)?;
    let before = ssh::Before::load(&mut conn, &eval, host)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let began = Instant::now();
    let answer = sentinel_ssh::hello(&before.device(to, SshLimits::default()), login).await;
    let time = began.elapsed();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    ssh::note(&mut conn, host, &answer)
        .await
        .map_err(ApiError::internal)?;
    Ok(match answer.got {
        Ok(name) => Ok((time, Some(name), None)),
        Err(e) => Err(e.to_string()),
    })
}

/// Tries a credential on a host's device. It only reads who the device is:
/// over SSH it signs in, looks at the prompt and signs out.
#[utoipa::path(post, path = "/api/v2/credentials/test", tag = "credentials", request_body = TestInput,
    responses((status = 200, description = "How it went; `ok` says whether it worked", body = TestReply),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The host has no address, or its name was not found", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many tries at once", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<TestInput>,
) -> Result<Json<TestReply>, ApiError> {
    may_see(&caller)?;
    if body.credential.is_some() {
        // The places in the request say where it goes.
        caller.require_person()?;
    }
    let _slot = TRIES.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other tests are still running. Try again in a few seconds.".to_owned())
    })?;
    let trial = {
        let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
        credentials::trial_of_any(
            &mut conn,
            &state.settings,
            body.host_id,
            body.credential_id,
            body.credential.as_ref(),
        )
        .await
        .map_err(error)?
    };
    let address = sentinel_probes::resolve(&trial.to, Duration::from_secs(5))
        .await
        .map_err(|e| ApiError::Conflict(format!("{e}.")))?;
    let to = SocketAddr::new(address, trial.port);
    let got = match &trial.login {
        SignIn::Snmp(login) => match state.snmp.hello(to, login, Limits::quick()).await {
            Ok(hello) => Ok((hello.time, hello.name, hello.description)),
            Err(e) => Err(e.to_string()),
        },
        SignIn::Ssh(login) => sign_in(&state, body.host_id, to, login).await?,
    };
    let reply = match &got {
        Ok((time, name, description)) => TestReply {
            ok: true,
            message: format!("{} accepts it.", trial.name),
            address: to.to_string(),
            time_ms: Some(sentinel_probes::millis(*time)),
            name: name.clone(),
            description: description.clone(),
        },
        Err(e) => TestReply {
            ok: false,
            message: e.clone(),
            address: to.to_string(),
            time_ms: None,
            name: None,
            description: None,
        },
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    if let (Some(id), None) = (body.credential_id, &body.credential) {
        use sentinel_store::credentials as store;
        match &got {
            Ok(_) => store::worked(&mut conn, id, body.host_id).await,
            Err(e) => store::failed(&mut conn, id, body.host_id, e).await,
        }
        .map_err(ApiError::internal)?;
    }
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: "credential.test",
                outcome: if reply.ok {
                    Outcome::Success
                } else {
                    Outcome::Failure
                },
                target: Some(("host", &body.host_id.to_string())),
                detail: json!({
                    "credential_id": body.credential_id,
                    "saved": body.credential.is_none(),
                    "to": reply.address,
                    "error": got.err(),
                }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(reply))
}
