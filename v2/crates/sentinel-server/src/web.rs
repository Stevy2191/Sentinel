//! Serves the built web UI (`v2/web`, `npm run build` output) from
//! `SENTINEL_WEB_DIR`.
//!
//! - A path whose last part has a file extension is a file: served if it
//!   exists, 404 if not (a missing script never gets the HTML page).
//! - Any other path is a page of the single-page app and gets `index.html`,
//!   so `/hosts/42` works on reload.
//! - `/assets/*` files have content hashes in their names and are cached for
//!   a year; `index.html` is never cached, so an upgrade shows at once.

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::api::AppState;
use crate::api::security::ui_csp_with_pictures_from;
use crate::maps::tiles::Tiles;

const NOT_INSTALLED: &str = "<!doctype html><title>Sentinel</title>\
<p>The Sentinel web interface is not installed on this server. \
The API is at <a href=\"/api/v2/openapi.json\">/api/v2/openapi.json</a>. \
Set SENTINEL_WEB_DIR to the folder with the built web interface.</p>";

/// Whether `dir` holds a built UI.
pub fn is_installed(dir: &Path) -> bool {
    dir.join("index.html").is_file()
}

/// Fallback handler for every path outside `/api/` and `/health`.
pub async fn serve(State(state): State<AppState>, req: Request) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Some(dir) = state.web_dir.as_deref().filter(|d| is_installed(d)) else {
        return (StatusCode::NOT_FOUND, Html(NOT_INSTALLED)).into_response();
    };
    let path = req.uri().path().to_owned();
    let is_file = path.rsplit('/').next().is_some_and(|last| last.contains('.'));
    let res = if is_file {
        serve_file_from(dir, req).await
    } else {
        with_map_pictures(&state, serve_index(dir, req).await).await
    };
    with_cache_headers(&path, is_file, res)
}

async fn serve_file_from(dir: &Path, req: Request) -> Response {
    match ServeDir::new(dir).oneshot(req).await {
        Ok(res) => res.map(Body::new),
        Err(never) => match never {},
    }
}

async fn serve_index(dir: &Path, req: Request) -> Response {
    let index: PathBuf = dir.join("index.html");
    match ServeFile::new(index).oneshot(req).await {
        Ok(res) => res.map(Body::new),
        Err(never) => match never {},
    }
}

/// Lets the page load the background of the geographic map, when that is on.
async fn with_map_pictures(state: &AppState, mut res: Response) -> Response {
    let tiles = match Tiles::load(&state.settings).await {
        Ok(tiles) => tiles,
        Err(e) => {
            // The page still opens, without that background.
            tracing::warn!(error = %e, "could not read the settings of the maps");
            None
        }
    };
    let policy = tiles
        .and_then(|t| t.origin())
        .and_then(|o| HeaderValue::from_str(&ui_csp_with_pictures_from(&o)).ok());
    if let Some(policy) = policy {
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    res
}

fn with_cache_headers(path: &str, is_file: bool, mut res: Response) -> Response {
    if !res.status().is_success() {
        return res;
    }
    let value = if is_file && path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    res
}
