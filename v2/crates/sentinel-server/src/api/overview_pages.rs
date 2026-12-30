//! `/api/v2/overview/pages`: Overview pages that people put together
//! themselves. Only the owner changes a page; a shared one can be opened by
//! everyone, who see their own hosts on it. Developer notes:
//! `v2/docs/dev/overview-pages.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use sentinel_store::overview_pages as store;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{CurrentUser, field_error};
use super::{ApiError, ApiJson, AppState};

/// Pages per person.
const MAX_PAGES: i64 = 20;
/// Boxes on a page.
const MAX_BOXES: usize = 40;
/// Columns of the grid.
const COLUMNS: u16 = 12;
/// Rows that a page can have.
const ROWS: u16 = 400;
/// How tall a box can be, in rows.
const TALLEST: u16 = 20;
/// Characters of a note.
const MAX_TEXT: usize = 2000;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", put(update).delete(remove))
}

/// A box on a page. The grid has 12 columns; a phone shows the boxes below
/// each other, in the order of the grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PageBox {
    /// What it is about: `hosts`, `services`, `problems` and so on.
    pub show: String,
    /// How that looks: `ring`, `kinds` and so on.
    #[serde(default)]
    pub style: String,
    /// Column of its left edge, from 0.
    pub x: u16,
    /// Row of its upper edge, from 0.
    pub y: u16,
    /// Columns.
    pub w: u16,
    /// Rows.
    pub h: u16,
    /// The words of a note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The saved graph it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<i64>,
}

/// A page.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverviewPageView {
    /// Id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Everyone can open it.
    pub shared: bool,
    /// It is yours: you can change it.
    pub mine: bool,
    /// Whose it is.
    pub owner: String,
    /// What is on it.
    pub boxes: Vec<PageBox>,
}

/// A page to save.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewPageInput {
    /// Its name, up to 64 characters.
    pub name: String,
    /// Let everyone open it.
    #[serde(default)]
    pub shared: bool,
    /// What is on it (at most 40).
    pub boxes: Vec<PageBox>,
}

fn word(text: &str) -> bool {
    text.len() <= 32 && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

impl OverviewPageInput {
    /// The name to save, and the boxes.
    fn checked(self) -> Result<(String, bool, serde_json::Value), ApiError> {
        let name = self.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err(field_error("name", "Give the page a name of 1 to 64 characters."));
        }
        if self.boxes.len() > MAX_BOXES {
            return Err(field_error("boxes", "A page can have at most 40 boxes."));
        }
        // What a box can show is up to the web app: one that it does not
        // know (made by a newer version) says so and can be removed.
        let fits = |b: &PageBox| {
            word(&b.show)
                && !b.show.is_empty()
                && word(&b.style)
                && b.w >= 1
                && b.x.saturating_add(b.w) <= COLUMNS
                && (1..=TALLEST).contains(&b.h)
                && b.y <= ROWS
        };
        if !self.boxes.iter().all(fits) {
            return Err(field_error("boxes", "A box does not fit on the page."));
        }
        if self.boxes.iter().any(|b| b.text.chars().count() > MAX_TEXT) {
            return Err(field_error("boxes", "A note can have at most 2,000 characters."));
        }
        let boxes = serde_json::to_value(&self.boxes).map_err(ApiError::internal)?;
        Ok((name, self.shared, boxes))
    }
}

fn view(p: store::OverviewPage, user: i64) -> OverviewPageView {
    OverviewPageView {
        id: p.id,
        name: p.name,
        shared: p.shared,
        mine: p.user_id == user,
        owner: p.owner,
        boxes: serde_json::from_value(p.boxes).unwrap_or_default(),
    }
}

fn taken() -> ApiError {
    field_error("name", "You already have a page with this name.")
}

fn gone() -> ApiError {
    ApiError::NotFound("This page is not there any more, or it is not yours.".to_owned())
}

/// Your pages by name, then those that others share.
#[utoipa::path(
    get, path = "/api/v2/overview/pages", tag = "status",
    responses(
        (status = 200, description = "The pages", body = [OverviewPageView]),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
) -> Result<Json<Vec<OverviewPageView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let pages = store::list(&mut conn, session.user.id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        pages.into_iter().map(|p| view(p, session.user.id)).collect(),
    ))
}

async fn one(state: &AppState, user: i64, id: i64) -> Result<Json<OverviewPageView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let pages = store::list(&mut conn, user).await.map_err(ApiError::internal)?;
    let page = pages.into_iter().find(|p| p.id == id).ok_or_else(gone)?;
    Ok(Json(view(page, user)))
}

/// Adds a page.
#[utoipa::path(
    post, path = "/api/v2/overview/pages", tag = "status",
    request_body = OverviewPageInput,
    responses(
        (status = 200, description = "Saved", body = OverviewPageView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 409, description = "Too many pages", body = super::ErrorBody),
        (status = 422, description = "Something is wrong", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    ApiJson(body): ApiJson<OverviewPageInput>,
) -> Result<Json<OverviewPageView>, ApiError> {
    let user = session.user.id;
    let (name, shared, boxes) = body.checked()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    if store::name_taken(&mut conn, user, &name, None)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(taken());
    }
    let id = store::insert(&mut conn, user, &name, shared, &boxes, MAX_PAGES)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| {
            ApiError::Conflict(format!("You already have {MAX_PAGES} pages. Delete one first."))
        })?;
    drop(conn);
    one(&state, user, id).await
}

/// Changes one of your pages.
#[utoipa::path(
    put, path = "/api/v2/overview/pages/{id}", tag = "status",
    params(("id" = i64, Path, description = "Page id")),
    request_body = OverviewPageInput,
    responses(
        (status = 200, description = "Saved", body = OverviewPageView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "Not one of your pages", body = super::ErrorBody),
        (status = 422, description = "Something is wrong", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<OverviewPageInput>,
) -> Result<Json<OverviewPageView>, ApiError> {
    let user = session.user.id;
    let (name, shared, boxes) = body.checked()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    if store::name_taken(&mut conn, user, &name, Some(id))
        .await
        .map_err(ApiError::internal)?
    {
        return Err(taken());
    }
    if !store::update(&mut conn, user, id, &name, shared, &boxes)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(gone());
    }
    drop(conn);
    one(&state, user, id).await
}

/// Deletes one of your pages.
#[utoipa::path(
    delete, path = "/api/v2/overview/pages/{id}", tag = "status",
    params(("id" = i64, Path, description = "Page id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "Not one of your pages", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    if store::delete(&mut conn, session.user.id, id)
        .await
        .map_err(ApiError::internal)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(gone())
    }
}
