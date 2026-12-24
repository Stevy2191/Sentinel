//! `/api/v2/views`: a list page's filters under a name, each person's own.
//! Developer notes: `v2/docs/dev/live-and-lists.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::{CurrentUser, field_error};
use super::{ApiError, ApiJson, AppState};

/// Views per person and page.
const MAX_VIEWS: i64 = 50;
/// Pages that have views.
const PAGES: &[&str] = &["hosts", "problems", "services"];

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).put(save))
        .route("/{id}", delete(remove))
}

/// Which page's views.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ViewParams {
    /// `hosts` or `services`.
    pub page: String,
}

/// A saved view.
#[derive(Debug, Serialize, ToSchema)]
pub struct ViewInfo {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// The page's query string, without the `?`.
    pub query: String,
}

/// A view to save.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveViewRequest {
    /// `hosts` or `services`.
    pub page: String,
    /// Name, up to 64 characters. The same name replaces the old view.
    pub name: String,
    /// The page's query string, without the `?` (at most 2,000 characters).
    pub query: String,
}

fn known(page: &str) -> Result<(), ApiError> {
    if PAGES.contains(&page) {
        Ok(())
    } else {
        Err(ApiError::BadRequest(format!(
            "page must be one of {}.",
            PAGES.join(", ")
        )))
    }
}

/// Your saved views of a page.
#[utoipa::path(
    get, path = "/api/v2/views", tag = "status",
    params(ViewParams),
    responses(
        (status = 200, description = "Your views, by name", body = [ViewInfo]),
        (status = 400, description = "No such page", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    params: Result<Query<ViewParams>, QueryRejection>,
) -> Result<Json<Vec<ViewInfo>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    known(&p.page)?;
    let views = state
        .store
        .saved_views(session.user.id, &p.page)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        views
            .into_iter()
            .map(|v| ViewInfo {
                id: v.id,
                name: v.name,
                query: v.query,
            })
            .collect(),
    ))
}

/// Saves a view.
#[utoipa::path(
    put, path = "/api/v2/views", tag = "status",
    request_body = SaveViewRequest,
    responses(
        (status = 200, description = "Saved", body = ViewInfo),
        (status = 400, description = "No such page", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 409, description = "Too many views", body = super::ErrorBody),
        (status = 422, description = "The name is wrong", body = super::ErrorBody),
    )
)]
pub async fn save(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    ApiJson(body): ApiJson<SaveViewRequest>,
) -> Result<Json<ViewInfo>, ApiError> {
    known(&body.page)?;
    let name = body.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(field_error("name", "Give the view a name of 1 to 64 characters."));
    }
    if body.query.chars().count() > 2000 {
        return Err(field_error("query", "The view has too many filters to save."));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let id = sentinel_store::views::save(
        &mut conn,
        session.user.id,
        &body.page,
        &name,
        &body.query,
        MAX_VIEWS,
    )
    .await
    .map_err(ApiError::internal)?
    .ok_or_else(|| {
        ApiError::Conflict(format!(
            "You already have {MAX_VIEWS} views here. Delete one first."
        ))
    })?;
    Ok(Json(ViewInfo {
        id,
        name,
        query: body.query,
    }))
}

/// Deletes one of your views.
#[utoipa::path(
    delete, path = "/api/v2/views/{id}", tag = "status",
    params(("id" = i64, Path, description = "View id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "Not one of your views", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if state
        .store
        .delete_saved_view(session.user.id, id)
        .await
        .map_err(ApiError::internal)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("The view was not found.".to_owned()))
    }
}
