//! SSH sign-ins of one's own: `/api/v2/own-credentials`. Every request is
//! about the caller's, also for administrators, and API tokens get none.
//! Developer notes: `v2/docs/dev/credentials.md`.

use std::collections::BTreeMap;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_ssh::{HostKey, Limits};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::{hosts, user_credentials};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::Caller;
use super::credentials::{TestReply, error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::configs::plan::Plans;
use crate::configs::session;
use crate::own_credentials::{self as own, Met, OwnCredential, OwnInput};
use crate::ssh::{self, Before};

/// Tries at once, for everyone together.
static TRIES: Semaphore = Semaphore::const_new(4);

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/own-credentials", get(list).post(create))
        .route("/own-credentials/test", post(test))
        .route("/own-credentials/{id}", put(update).delete(remove))
}

/// The caller's own.
#[utoipa::path(get, path = "/api/v2/own-credentials", tag = "own credentials",
    responses((status = 200, body = [OwnCredential]),
              (status = 403, description = "Not with an API token", body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<OwnCredential>>, ApiError> {
    caller.require_person()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = own::list(&mut conn, state.settings.keys(), caller.user.id).await;
    Ok(Json(all.map_err(ApiError::internal)?))
}

async fn save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    input: &OwnInput,
) -> Result<OwnCredential, ApiError> {
    caller.require_recent_mfa()?;
    let (actor, origin) = (caller.actor(), caller.origin());
    own::save(
        &state.store,
        &state.settings,
        caller.user.id,
        id,
        input,
        &actor,
        &origin,
    )
    .await
    .map_err(error)
}

/// Makes one (asks for a recent second step).
#[utoipa::path(post, path = "/api/v2/own-credentials", tag = "own credentials", request_body = OwnInput,
    responses((status = 201, body = OwnCredential), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(input): ApiJson<OwnInput>,
) -> Result<(StatusCode, Json<OwnCredential>), ApiError> {
    let made = save(&state, &caller, None, &input).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes one (asks for a recent second step). Secrets that are left out
/// stay.
#[utoipa::path(put, path = "/api/v2/own-credentials/{id}", tag = "own credentials", request_body = OwnInput,
    params(("id" = i64, Path, description = "Credential")),
    responses((status = 200, body = OwnCredential), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(input): ApiJson<OwnInput>,
) -> Result<Json<OwnCredential>, ApiError> {
    Ok(Json(save(&state, &caller, Some(id), &input).await?))
}

/// Deletes one.
#[utoipa::path(delete, path = "/api/v2/own-credentials/{id}", tag = "own credentials",
    params(("id" = i64, Path, description = "Credential")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require_person()?;
    own::delete(
        &state.store,
        caller.user.id,
        id,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Writes down what a person's own sign-in was for, not which one.
async fn note(
    state: &AppState,
    caller: &Caller,
    action: &str,
    host: i64,
    ok: bool,
    detail: Value,
) -> Result<(), ApiError> {
    let event = AuditEvent {
        action,
        outcome: if ok { Outcome::Success } else { Outcome::Failure },
        target: Some(("host", &host.to_string())),
        detail,
    };
    state
        .store
        .audit(&caller.actor(), &caller.origin(), &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

async fn name_of(conn: &mut PgConnection, host: i64) -> Result<String, ApiError> {
    let found = hosts::get(conn, host, false).await.map_err(ApiError::internal)?;
    Ok(found.map_or_else(String::new, |h| h.name))
}

/// Makes sure that a host's device may get the caller's password, and answers
/// with its key. If they did not say so yet, that is an error with the key,
/// and `yes` is its fingerprint once they do. Saying so asks for a recent
/// second step: the next sign-in sends the password there.
async fn may_get_it(
    state: &AppState,
    caller: &Caller,
    host: i64,
    yes: Option<&str>,
) -> Result<HostKey, ApiError> {
    let (key, to, changed) = match own::meet(&state.store, caller.user.id, host)
        .await
        .map_err(error)?
    {
        Met::Yes(key) => return Ok(key),
        Met::No { key, to, changed } => (key, to, changed),
    };
    if yes != Some(key.fingerprint.as_str()) {
        let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
        let name = name_of(&mut conn, host).await?;
        return Err(ApiError::UnknownDevice(BTreeMap::from([
            ("host".to_owned(), name),
            ("address".to_owned(), to.to_string()),
            ("kind".to_owned(), key.kind),
            ("fingerprint".to_owned(), key.fingerprint),
            ("changed".to_owned(), changed.to_string()),
        ])));
    }
    caller.require_recent_mfa()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    user_credentials::meet(&mut conn, caller.user.id, host, &key.kind, &key.fingerprint)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let detail = json!({ "to": to.to_string(), "kind": key.kind, "fingerprint": key.fingerprint });
    note(state, caller, "own_credential.device", host, true, detail).await?;
    Ok(key)
}

/// Checks that the caller may use this credential on a host's device now: it
/// is theirs, they are a person, and the device may get it. Whether they may
/// do anything on the host is for the caller of this to check first.
pub(super) async fn allow(
    state: &AppState,
    caller: &Caller,
    credential: i64,
    host: i64,
    yes: Option<&str>,
) -> Result<(), ApiError> {
    caller.require_person()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let theirs = own::is_of(&mut conn, caller.user.id, credential).await;
    drop(conn);
    if !theirs.map_err(ApiError::internal)? {
        return Err(ApiError::NotFound("The credential was not found.".to_owned()));
    }
    may_get_it(state, caller, host, yes).await.map(drop)
}

/// Writes down that a copy of a configuration was asked for with one.
pub(super) async fn note_copy(state: &AppState, caller: &Caller, host: i64) -> Result<(), ApiError> {
    note(state, caller, "own_credential.copy", host, true, json!({})).await
}

/// What to try on which host.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnTest {
    /// A host on which the caller may use tools or work on problems.
    pub host_id: i64,
    /// A saved one of theirs.
    #[serde(default)]
    pub credential_id: Option<i64>,
    /// One that is not saved yet, or `credential_id` with changes: secrets
    /// that are left out are the saved ones. It needs no name.
    #[serde(default)]
    pub credential: Option<OwnInput>,
    /// The fingerprint from an `unknown_device` answer: this device may get
    /// the password.
    #[serde(default)]
    pub device_key: Option<String>,
}

/// Signs in to a host's device and out again.
#[utoipa::path(post, path = "/api/v2/own-credentials/test", tag = "own credentials", request_body = OwnTest,
    responses((status = 200, description = "How it went; `ok` says whether it worked", body = TestReply),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "`unknown_device`: say first that the device may get the password. Its `fingerprint`, `kind` and `address`, and the name of the `host`, are in `fields`", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many tries at once", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<OwnTest>,
) -> Result<Json<TestReply>, ApiError> {
    caller.require_person()?;
    let host = body.host_id;
    match caller
        .require_on_host(&state.store, Permission::ToolsUse, host)
        .await
    {
        Err(ApiError::Forbidden) => {
            caller
                .require_on_host(&state.store, Permission::ProblemsAct, host)
                .await?;
        }
        other => other?,
    }
    let _slot = TRIES.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other tests are still running. Try again in a few seconds.".to_owned())
    })?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let keys = state.settings.keys();
    let input = body.credential.as_ref();
    let login = own::login(&mut conn, keys, caller.user.id, body.credential_id, input)
        .await
        .map_err(error)?;
    drop(conn);
    let key = may_get_it(&state, &caller, host, body.device_key.as_deref()).await?;

    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let plans = Plans::load(&mut conn).await.map_err(ApiError::internal)?;
    let before = Before::load(&mut conn, &plans.eval, host)
        .await
        .map_err(ApiError::internal)?
        .must_be(key);
    let name = name_of(&mut conn, host).await?;
    drop(conn);
    let to = session::address(&state.store, &plans, host)
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::Conflict)?;
    let began = Instant::now();
    let answer = sentinel_ssh::hello(&before.device(to, Limits::default()), &login).await;
    let time = began.elapsed();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    ssh::note(&mut conn, host, &answer)
        .await
        .map_err(ApiError::internal)?;
    let failed = answer.got.as_ref().err().map(ToString::to_string);
    if let (Some(id), None) = (body.credential_id, input) {
        own::used(&mut conn, id, host, failed.as_deref())
            .await
            .map_err(ApiError::internal)?;
    }
    drop(conn);
    let detail = json!({ "to": to.to_string(), "error": failed });
    note(
        &state,
        &caller,
        "own_credential.test",
        host,
        failed.is_none(),
        detail,
    )
    .await?;
    Ok(Json(TestReply {
        ok: failed.is_none(),
        message: failed.clone().unwrap_or_else(|| format!("{name} accepts it.")),
        address: to.to_string(),
        time_ms: failed.is_none().then(|| sentinel_probes::millis(time)),
        name: answer.got.ok(),
        description: None,
    }))
}
