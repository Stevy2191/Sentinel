//! `/api/v2/help`: your own Help articles and their pictures. The articles
//! that come with Sentinel are part of the web app. Developer notes:
//! `v2/docs/dev/help.md`.

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::help::{self, ArticleInput, ArticleSource, ArticleView, HelpError, MAX_IMAGE};
use crate::markdown;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/articles", get(list).post(create))
        .route("/articles/{slug}", get(read).put(update).delete(remove))
        .route("/preview", post(preview))
        // Base64 needs a third more.
        .route(
            "/images",
            post(add_image).layer(DefaultBodyLimit::max(MAX_IMAGE / 3 * 4 + 1_024)),
        )
        .route("/images/{id}", get(image))
}

pub(super) fn help_error(e: HelpError) -> ApiError {
    match e {
        HelpError::NotFound(_) => ApiError::NotFound(e.to_string()),
        HelpError::InUse(_) => ApiError::Conflict(e.to_string()),
        HelpError::Invalid(fields) => ApiError::Validation(fields),
        HelpError::Store(e) => ApiError::internal(e),
    }
}

/// Your own articles, with their text, by title. Everyone who can sign in
/// may read them.
#[utoipa::path(get, path = "/api/v2/help/articles", tag = "help",
    responses((status = 200, body = [ArticleView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    _caller: Caller,
) -> Result<Json<Vec<ArticleView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    help::list(&mut conn).await.map(Json).map_err(help_error)
}

/// An article's Markdown, to edit it.
#[utoipa::path(get, path = "/api/v2/help/articles/{slug}", tag = "help",
    params(("slug" = String, Path, description = "Its address: our-...")),
    responses((status = 200, body = ArticleSource), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    _caller: Caller,
    Path(slug): Path<String>,
) -> Result<Json<ArticleSource>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    help::source(&mut conn, &slug).await.map(Json).map_err(help_error)
}

async fn save(
    state: &AppState,
    caller: &Caller,
    slug: Option<&str>,
    body: &ArticleInput,
) -> Result<ArticleView, ApiError> {
    caller.require(Permission::SettingsManage)?;
    help::save(&state.store, slug, body, &caller.actor(), &caller.origin())
        .await
        .map_err(help_error)
}

/// Adds an article.
#[utoipa::path(post, path = "/api/v2/help/articles", tag = "help", request_body = ArticleInput,
    responses((status = 201, body = ArticleView), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ArticleInput>,
) -> Result<(StatusCode, Json<ArticleView>), ApiError> {
    let a = save(&state, &caller, None, &body).await?;
    Ok((StatusCode::CREATED, Json(a)))
}

/// Changes an article. Its address stays the same.
#[utoipa::path(put, path = "/api/v2/help/articles/{slug}", tag = "help", request_body = ArticleInput,
    params(("slug" = String, Path, description = "Its address: our-...")),
    responses((status = 200, body = ArticleView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(slug): Path<String>,
    ApiJson(body): ApiJson<ArticleInput>,
) -> Result<Json<ArticleView>, ApiError> {
    save(&state, &caller, Some(&slug), &body).await.map(Json)
}

/// Deletes an article that is nobody's runbook.
#[utoipa::path(delete, path = "/api/v2/help/articles/{slug}", tag = "help",
    params(("slug" = String, Path, description = "Its address: our-...")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "It is a runbook; the message says of what", body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(slug): Path<String>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    help::delete(&state.store, &slug, &caller.actor(), &caller.origin())
        .await
        .map_err(help_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Markdown to look at.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ArticlePreviewRequest {
    /// Markdown.
    pub body: String,
}

/// How it will look.
#[derive(Debug, Serialize, ToSchema)]
pub struct ArticlePreview {
    /// Safe HTML.
    pub html: String,
}

/// Shows Markdown as it will look. Nothing is saved.
#[utoipa::path(post, path = "/api/v2/help/preview", tag = "help", request_body = ArticlePreviewRequest,
    responses((status = 200, body = ArticlePreview), (status = 403, body = super::ErrorBody)))]
pub async fn preview(
    caller: Caller,
    ApiJson(body): ApiJson<ArticlePreviewRequest>,
) -> Result<Json<ArticlePreview>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    Ok(Json(ArticlePreview {
        html: markdown::article("", &body.body).html,
    }))
}

/// A picture for an article.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ImageRequest {
    /// PNG, JPEG, GIF or WebP, at most 5 MB, in Base64.
    pub data: String,
}

/// Where a picture is.
#[derive(Debug, Serialize, ToSchema)]
pub struct ImageAdded {
    /// For the article: `![](/api/v2/help/images/12)`.
    pub url: String,
}

/// Keeps a picture for an article. One that no article shows is removed
/// after a day.
#[utoipa::path(post, path = "/api/v2/help/images", tag = "help", request_body = ImageRequest,
    responses((status = 201, body = ImageAdded), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn add_image(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ImageRequest>,
) -> Result<(StatusCode, Json<ImageAdded>), ApiError> {
    caller.require(Permission::SettingsManage)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let url = help::add_image(&mut conn, &body.data).await.map_err(help_error)?;
    Ok((StatusCode::CREATED, Json(ImageAdded { url })))
}

/// A picture of an article.
#[utoipa::path(get, path = "/api/v2/help/images/{id}", tag = "help",
    params(("id" = i64, Path, description = "Picture id")),
    responses((status = 200, description = "The picture", content_type = "image/*"),
              (status = 401, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn image(
    State(state): State<AppState>,
    _caller: Caller,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (kind, data) = sentinel_store::help::image(&mut conn, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("The picture was not found.".to_owned()))?;
    Ok(([(header::CONTENT_TYPE, kind)], data).into_response())
}
