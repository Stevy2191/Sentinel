//! `/api/v2/backups`: the Backups page (phase 4, H2 and H3). For
//! administrators only: a restore replaces everyone's accounts. Getting a
//! file and restoring one need a recent second step. The backup key is not
//! here, on purpose. Developer notes: `v2/docs/dev/backups.md`.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_backup::BackupError;
use sentinel_backup::file::{Contents, Reason};
use sentinel_backup::shelf::Kept;
use sentinel_store::backups::{Trial, recent, trials};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower::ServiceExt;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::backups::BackupsError;
use crate::backups::copies::{self, CopiesError};
use crate::backups::desk::{Desk, Fit, Job};
use crate::backups::restore::RestoreFailed;
use crate::settings::SettingDef;

/// Largest part of an upload. Proxies refuse large requests (Cloudflare over
/// 100 MB), so a file comes in many.
pub(super) const MAX_PART: usize = 32 * 1024 * 1024;
/// Which key the administrators said they keep a copy of.
const KEY_SAVED: &str = "backup.key_saved";

/// The `/api/v2/backups` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(read).post(create))
        .route("/key-saved", post(key_saved))
        .route("/copies/test", post(test_copies))
        .route("/uploads", post(upload_start))
        .route(
            "/uploads/{id}",
            put(upload_part)
                .post(upload_finish)
                .layer(DefaultBodyLimit::max(MAX_PART)),
        )
        .route("/{name}", get(details))
        .route("/{name}/file", get(download))
        .route("/{name}/restore", post(restore))
}

/// Missing where the server runs without them, as in most tests.
pub(super) type Found = Option<Extension<Desk>>;

fn desk(found: Found, caller: &Caller) -> Result<Desk, ApiError> {
    if !caller.access.admin {
        return Err(ApiError::Forbidden);
    }
    found
        .map(|Extension(d)| d)
        .ok_or_else(|| ApiError::NotFound("This server makes no backups.".to_owned()))
}

pub(super) fn backups_error(e: BackupsError) -> ApiError {
    match e {
        BackupsError::Busy | BackupsError::NoPlace(_) | BackupsError::Empty => {
            ApiError::Conflict(sentence(&e))
        }
        BackupsError::Backup(e) => file_error(e),
        e => ApiError::internal(e),
    }
}

pub(super) fn file_error(e: BackupError) -> ApiError {
    match e {
        // The page shows why: it is the server's own disk.
        BackupError::Random(_) => ApiError::internal(e),
        e => ApiError::Conflict(sentence(&e)),
    }
}

pub(super) fn restore_error(e: RestoreFailed) -> ApiError {
    match e {
        RestoreFailed::Other(e) => backups_error(e),
        RestoreFailed::Backup(e) => file_error(e),
        RestoreFailed::Database(_) | RestoreFailed::Key(_) => ApiError::internal(e),
        e => ApiError::Conflict(sentence(&e)),
    }
}

/// An error as a sentence of its own.
fn sentence(e: &impl ToString) -> String {
    let text = e.to_string();
    let mut chars = text.chars();
    let first: String = chars
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    format!("{first}{}.", chars.as_str().trim_end_matches('.'))
}

/// A backup.
#[derive(Debug, Serialize, ToSchema)]
pub struct BackupView {
    /// Its file name, which is also its id.
    pub name: String,
    /// Bytes.
    pub bytes: u64,
    /// The rest; null when the file cannot be read.
    pub about: Option<AboutView>,
    /// Its last trial restore; null when it was not tried.
    pub tried: Option<TrialView>,
}

/// A trial restore: beside the database in use, and thrown away again.
#[derive(Debug, Serialize, ToSchema)]
pub struct TrialView {
    /// Began (Unix seconds).
    pub at: i64,
    /// Why it failed; null when it worked.
    pub error: Option<String>,
}

/// What a backup says about itself.
#[derive(Debug, Serialize, ToSchema)]
pub struct AboutView {
    /// Made (Unix seconds).
    pub made_at: i64,
    /// `nightly`, `manual` or `update`.
    #[schema(value_type = String)]
    pub reason: Reason,
    /// `full` or `settings`.
    #[schema(value_type = String)]
    pub contents: Contents,
    /// The Sentinel that made it.
    pub sentinel: String,
    /// The newest migration of its database.
    pub schema: i64,
    /// Whether it can be restored here.
    pub fit: Fit,
}

/// A backup that was tried.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunView {
    /// `nightly`, `manual` or `update`.
    pub reason: String,
    /// Began (Unix seconds).
    pub started_at: i64,
    /// Ended (Unix seconds).
    pub finished_at: i64,
    /// Its size; null when it failed.
    pub bytes: Option<i64>,
    /// Why it failed.
    pub error: Option<String>,
}

/// The copies elsewhere.
#[derive(Debug, Serialize, ToSchema)]
pub struct CopiesView {
    /// Where, in words.
    pub place: String,
    /// The last time that every backup was there (Unix seconds).
    pub ok_at: Option<i64>,
    /// How many were there then.
    pub files: i64,
    /// Their size in bytes.
    pub bytes: i64,
    /// Why it fails now.
    pub error: Option<String>,
}

/// The Backups page.
#[derive(Debug, Serialize, ToSchema)]
pub struct BackupsView {
    /// Why there is no place for backups.
    pub no_place: Option<String>,
    /// Somebody said that a copy of the backup key is kept elsewhere.
    pub key_saved: bool,
    /// What an administrator started, and what became of it.
    pub job: Option<Job>,
    /// The last one tried.
    pub last: Option<RunView>,
    /// The copies elsewhere; null while they are off or none was tried.
    pub copies: Option<CopiesView>,
    /// All of them, newest first.
    pub backups: Vec<BackupView>,
}

async fn tried(state: &AppState) -> Result<Vec<Trial>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    trials(&mut conn).await.map_err(ApiError::internal)
}

fn view(desk: &Desk, kept: Kept, trials: &[Trial]) -> BackupView {
    BackupView {
        tried: trials.iter().find(|t| t.file == kept.name).map(|t| TrialView {
            at: t.started_at,
            error: t.error.clone(),
        }),
        about: kept.header.map(|h| AboutView {
            fit: desk.fit(&h),
            made_at: h.created_at,
            reason: h.reason,
            contents: h.contents,
            sentinel: h.sentinel,
            schema: h.schema,
        }),
        name: kept.name,
        bytes: kept.bytes,
    }
}

/// The backups on this server, and how the last one went.
#[utoipa::path(get, path = "/api/v2/backups", tag = "backups",
    responses((status = 200, body = BackupsView), (status = 403, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    found: Found,
) -> Result<Json<BackupsView>, ApiError> {
    let desk = desk(found, &caller)?;
    // Before the list: a backup that ends in between must not be missing from
    // a page that says nothing runs.
    let job = desk.job();
    let backups = desk.backups();
    // Before the list: what is over by now is on it.
    let job = desk.job();
    let no_place = backups.check_place().err().map(|e| sentence(&e));
    let kept = if no_place.is_none() {
        backups.shelf().list().map_err(file_error)?
    } else {
        Vec::new()
    };
    let saved = state.store.setting(KEY_SAVED).await.map_err(ApiError::internal)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let last = recent(&mut conn, 1).await.map_err(ApiError::internal)?;
    let copies = match copies::place(&state.settings, &[]).await {
        Ok(None) => None,
        _ => sentinel_store::backups::copies(&mut conn)
            .await
            .map_err(ApiError::internal)?,
    };
    drop(conn);
    let tried = tried(&state).await?;
    Ok(Json(BackupsView {
        no_place,
        key_saved: saved == Some(json!(backups.key().id())),
        job,
        last: last.into_iter().next().map(|r| RunView {
            reason: r.reason,
            started_at: r.started_at,
            finished_at: r.finished_at,
            bytes: r.bytes,
            error: r.error,
        }),
        copies: copies.map(|c| CopiesView {
            place: c.place,
            ok_at: c.ok_at,
            files: c.files,
            bytes: c.bytes,
            error: c.error,
        }),
        backups: kept.into_iter().map(|k| view(&desk, k, &tried)).collect(),
    }))
}

/// Starts a backup, of what the settings say. `GET /backups` tells how it is.
#[utoipa::path(post, path = "/api/v2/backups", tag = "backups",
    responses((status = 202), (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn create(caller: Caller, found: Found) -> Result<StatusCode, ApiError> {
    let desk = desk(found, &caller)?;
    let contents = desk.backups().contents().await.map_err(backups_error)?;
    desk.back_up(contents, caller.actor(), caller.origin())
        .map_err(backups_error)?;
    Ok(StatusCode::ACCEPTED)
}

/// Remembers that a copy of the backup key is kept elsewhere, so the page no
/// longer reminds of it.
#[utoipa::path(post, path = "/api/v2/backups/key-saved", tag = "backups",
    responses((status = 204), (status = 403, body = super::ErrorBody)))]
pub async fn key_saved(
    State(state): State<AppState>,
    caller: Caller,
    found: Found,
) -> Result<StatusCode, ApiError> {
    let desk = desk(found, &caller)?;
    let id = json!(desk.backups().key().id());
    state
        .store
        .set_setting(KEY_SAVED, &id, &caller.user.username)
        .await
        .map_err(ApiError::internal)?;
    desk.audit(
        "backup.key_saved",
        &caller.actor(),
        &caller.origin(),
        json!({ "key_id": id }),
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Settings that are not saved yet.
#[derive(Debug, Deserialize, ToSchema)]
pub struct TestCopiesRequest {
    /// New values by key, as in `PUT /settings`; the others are as saved.
    pub changes: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Writes a small file where the copies would go with these settings, and
/// removes it again. Needs a recent second step.
#[utoipa::path(post, path = "/api/v2/backups/copies/test", tag = "backups", request_body = TestCopiesRequest,
    responses((status = 204, description = "It works"), (status = 403, body = super::ErrorBody),
              (status = 409, description = "It does not, and why", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn test_copies(
    State(state): State<AppState>,
    caller: Caller,
    found: Found,
    ApiJson(req): ApiJson<TestCopiesRequest>,
) -> Result<StatusCode, ApiError> {
    let desk = desk(found, &caller)?;
    caller.require_recent_mfa()?;
    let mut changes = Vec::new();
    for (key, value) in req.changes {
        let def = SettingDef::find(&key)
            .filter(|d| d.key.starts_with("backup."))
            .ok_or_else(|| field_error(&key, "There is no such setting."))?;
        changes.push((def, value));
    }
    let wrong = state
        .settings
        .retype(&changes)
        .await
        .map_err(ApiError::internal)?;
    if !wrong.is_empty() {
        return Err(ApiError::Validation(
            wrong.into_iter().map(|(k, why)| (k.to_owned(), why)).collect(),
        ));
    }
    let failed = |e: CopiesError| match e {
        CopiesError::Offsite(e) => ApiError::Conflict(sentence(&e)),
        CopiesError::Backups(e) => backups_error(e),
    };
    let place = copies::place(&state.settings, &changes)
        .await
        .map_err(failed)?
        .ok_or_else(|| field_error("backup.copies", "Choose where the copies go."))?;
    desk.backups().try_place(&place).await.map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}

fn find(desk: &Desk, name: &str) -> Result<Kept, ApiError> {
    let all = desk.backups().shelf().list().map_err(file_error)?;
    all.into_iter()
        .find(|k| k.name == name)
        .ok_or_else(|| ApiError::NotFound("There is no backup of this name.".to_owned()))
}

/// One backup, for whoever may get it: needs a recent second step, like the
/// file itself.
#[utoipa::path(get, path = "/api/v2/backups/{name}", tag = "backups",
    params(("name" = String, Path, description = "Its file name")),
    responses((status = 200, body = BackupView), (status = 404, body = super::ErrorBody),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody)))]
pub async fn details(
    State(state): State<AppState>,
    caller: Caller,
    found: Found,
    Path(name): Path<String>,
) -> Result<Json<BackupView>, ApiError> {
    let desk = desk(found, &caller)?;
    caller.require_recent_mfa()?;
    let kept = find(&desk, &name)?;
    Ok(Json(view(&desk, kept, &tried(&state).await?)))
}

/// The file, encrypted. Needs a recent second step.
#[utoipa::path(get, path = "/api/v2/backups/{name}/file", tag = "backups",
    params(("name" = String, Path, description = "Its file name")),
    responses((status = 200, description = "The file", content_type = "application/octet-stream"),
              (status = 404, body = super::ErrorBody),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody)))]
pub async fn download(
    caller: Caller,
    found: Found,
    Path(name): Path<String>,
    req: Request,
) -> Result<Response, ApiError> {
    let desk = desk(found, &caller)?;
    caller.require_recent_mfa()?;
    let kept = find(&desk, &name)?;
    let path = desk
        .backups()
        .shelf()
        .path(&kept.name)
        .ok_or_else(|| ApiError::NotFound("There is no backup of this name.".to_owned()))?;
    desk.audit(
        "backup.download",
        &caller.actor(),
        &caller.origin(),
        json!({ "file": kept.name }),
    )
    .await
    .map_err(ApiError::internal)?;
    let mut res = tower_http::services::ServeFile::new(path)
        .oneshot(req)
        .await
        .map_err(ApiError::internal)?
        .into_response();
    // The name has only letters, digits, dashes and dots.
    let attachment = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", kept.name));
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_DISPOSITION,
        attachment.map_err(ApiError::internal)?,
    );
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    Ok(res)
}

/// Starts a restore. When it succeeds the server starts anew and everybody
/// signs in again; when it fails nothing has changed, and `GET /backups`
/// says why. Needs a recent second step.
#[utoipa::path(post, path = "/api/v2/backups/{name}/restore", tag = "backups",
    params(("name" = String, Path, description = "Its file name")),
    responses((status = 202), (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody)))]
pub async fn restore(caller: Caller, found: Found, Path(name): Path<String>) -> Result<StatusCode, ApiError> {
    let desk = desk(found, &caller)?;
    caller.require_recent_mfa()?;
    let path = desk
        .backups()
        .shelf()
        .path(&name)
        .ok_or_else(|| ApiError::NotFound("There is no backup of this name.".to_owned()))?;
    desk.restore(path, caller.actor(), caller.origin())
        .await
        .map_err(restore_error)?;
    Ok(StatusCode::ACCEPTED)
}

/// An upload that began.
#[derive(Debug, Serialize, ToSchema)]
pub struct UploadView {
    /// Its id.
    pub id: String,
}

/// Begins to upload a backup. One that was not finished is given up.
#[utoipa::path(post, path = "/api/v2/backups/uploads", tag = "backups",
    responses((status = 201, body = UploadView), (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn upload_start(caller: Caller, found: Found) -> Result<(StatusCode, Json<UploadView>), ApiError> {
    let desk = desk(found, &caller)?;
    let id = desk.start_upload().map_err(backups_error)?;
    Ok((StatusCode::CREATED, Json(UploadView { id })))
}

/// Where a part of an upload goes.
#[derive(Debug, Deserialize)]
pub struct PartParams {
    /// How much came before it, in bytes.
    pub at: u64,
}

/// A part of the file, up to 32 MB, as `application/octet-stream`.
#[utoipa::path(put, path = "/api/v2/backups/uploads/{id}", tag = "backups",
    params(("id" = String, Path, description = "The upload"),
           ("at" = u64, Query, description = "How much came before it, in bytes")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn upload_part(
    caller: Caller,
    found: Found,
    Path(id): Path<String>,
    Query(params): Query<PartParams>,
    part: Bytes,
) -> Result<StatusCode, ApiError> {
    let desk = desk(found, &caller)?;
    tokio::task::spawn_blocking(move || desk.add_part(&id, params.at, &part))
        .await
        .map_err(ApiError::internal)?
        .map_err(file_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The upload is complete: puts it with the other backups.
#[utoipa::path(post, path = "/api/v2/backups/uploads/{id}", tag = "backups",
    params(("id" = String, Path, description = "The upload")),
    responses((status = 201, body = BackupView), (status = 403, body = super::ErrorBody),
              (status = 422, description = "Not a backup", body = super::ErrorBody)))]
pub async fn upload_finish(
    caller: Caller,
    found: Found,
    Path(id): Path<String>,
    ApiJson(_): ApiJson<serde_json::Value>,
) -> Result<(StatusCode, Json<BackupView>), ApiError> {
    let desk = desk(found, &caller)?;
    let name = desk.backups().shelf().finish_upload(&id).map_err(|e| match e {
        BackupError::NotABackup | BackupError::TooNew => field_error("file", &sentence(&e)),
        e => file_error(e),
    })?;
    desk.audit(
        "backup.upload",
        &caller.actor(),
        &caller.origin(),
        json!({ "file": name }),
    )
    .await
    .map_err(ApiError::internal)?;
    let kept = find(&desk, &name)?;
    Ok((StatusCode::CREATED, Json(view(&desk, kept, &[]))))
}
