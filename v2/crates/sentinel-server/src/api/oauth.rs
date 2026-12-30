//! How an AI app without a key finds out where to sign in, and gets its
//! tokens: OAuth 2.1, as the Model Context Protocol asks (RFC 9728, 8414,
//! 7591, 7636, 9207). Only apps talk to these, never the web app, so the
//! answers have the shape of OAuth and not of our API. What they do is
//! `crate::assistants::sign_in`.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use super::security::ClientInfo;
use super::{ApiError, AppState};
use crate::alerts::text_setting;
use crate::assistants::sign_in::{self, No};

/// Says where `/mcp` lets apps sign in.
pub const RESOURCE: &str = "/.well-known/oauth-protected-resource/mcp";
/// Where apps get tokens.
pub const TOKEN: &str = "/oauth/token";
const REGISTER: &str = "/oauth/register";
/// Sentinel's page, for the person.
const PAGE: &str = "/connect-assistant";

/// The endpoints; none of them is there while assistants are off.
pub fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route(RESOURCE, get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .route(REGISTER, post(register))
        .route(TOKEN, post(token))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), only_when_on))
}

async fn only_when_on(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let mut res = match crate::assistants::enabled(&state.settings).await {
        Ok(true) => next.run(req).await,
        Ok(false) => ApiError::NotFound("AI assistants are turned off.".to_owned()).into_response(),
        Err(e) => ApiError::internal(e).into_response(),
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

fn no(status: StatusCode, error: &str, why: &str) -> Response {
    (status, Json(json!({ "error": error, "error_description": why }))).into_response()
}

async fn base(state: &AppState, client: &ClientInfo) -> Result<String, Response> {
    sign_in::base_at(state, client.host.as_deref())
        .await
        .ok_or_else(|| {
            ApiError::NotFound("Set Sentinel's external address first (Admin > Settings).".to_owned())
                .into_response()
        })
}

async fn resource(
    State(state): State<AppState>,
    Extension(client): Extension<ClientInfo>,
) -> Result<Json<Value>, Response> {
    let base = base(&state, &client).await?;
    Ok(Json(json!({
        "resource": format!("{base}/mcp"),
        "resource_name": "Sentinel",
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
    })))
}

async fn server(
    State(state): State<AppState>,
    Extension(client): Extension<ClientInfo>,
) -> Result<Json<Value>, Response> {
    let base = base(&state, &client).await?;
    // The person goes to the address that they know; it need not be on the
    // internet.
    let page = text_setting(&state.settings, "general.external_url")
        .await
        .unwrap_or_else(|| base.clone());
    Ok(Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{page}{PAGE}"),
        "token_endpoint": format!("{base}{TOKEN}"),
        "registration_endpoint": format!("{base}{REGISTER}"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })))
}

#[derive(Debug, Deserialize)]
struct NewApp {
    #[serde(default)]
    client_name: Option<String>,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

async fn register(State(state): State<AppState>, body: Bytes) -> Response {
    let Ok(app) = serde_json::from_slice::<NewApp>(&body) else {
        return no(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "Send client_name and redirect_uris as JSON.",
        );
    };
    match sign_in::register(&state, app.client_name.as_deref(), &app.redirect_uris) {
        Ok(Some((id, redirects))) => (
            StatusCode::CREATED,
            Json(json!({
                "client_id": id,
                "client_name": app.client_name,
                "redirect_uris": redirects,
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        )
            .into_response(),
        Ok(None) => no(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "Sentinel lets in Claude, ChatGPT and programs on your own computer this way. Others connect with a key.",
        ),
        Err(e) => e.into_response(),
    }
}

async fn token(State(state): State<AppState>, body: Bytes) -> Response {
    let form: HashMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
    let get = |k: &str| form.get(k).map(String::as_str);
    let resource = get("resource");
    let result = match (get("grant_type"), get("client_id")) {
        (Some("authorization_code"), Some(client)) => {
            let (Some(code), Some(redirect), Some(verifier)) =
                (get("code"), get("redirect_uri"), get("code_verifier"))
            else {
                return no(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "Send code, redirect_uri and code_verifier.",
                );
            };
            sign_in::trade_code(&state, code, client, redirect, verifier, resource).await
        }
        (Some("refresh_token"), Some(client)) => {
            let Some(token) = get("refresh_token") else {
                return no(StatusCode::BAD_REQUEST, "invalid_request", "Send refresh_token.");
            };
            sign_in::refresh(&state, token, client, resource).await
        }
        (Some(_), Some(_)) => {
            return no(
                StatusCode::BAD_REQUEST,
                "unsupported_grant_type",
                "Use authorization_code or refresh_token.",
            );
        }
        _ => {
            return no(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "Send grant_type and client_id as a form.",
            );
        }
    };
    match result {
        Ok(t) => Json(json!({
            "access_token": t.access,
            "token_type": "Bearer",
            "expires_in": sign_in::LASTS,
            "refresh_token": t.refresh,
        }))
        .into_response(),
        Err(No::Grant) => no(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "Connect again in the app.",
        ),
        Err(No::Target) => no(
            StatusCode::BAD_REQUEST,
            "invalid_target",
            "This is not Sentinel's address.",
        ),
        Err(No::Internal(e)) => e.into_response(),
    }
}
