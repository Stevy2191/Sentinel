//! `/mcp`: the Model Context Protocol, for AI assistants. One endpoint that
//! takes a POST and answers with JSON. There are no sessions and no streams:
//! nothing is kept between two requests, so a restart or a proxy in between
//! does not matter.
//!
//! It speaks the protocol of 2026-07-28, where each request says everything
//! about itself, and the older ones that start with `initialize`. What the
//! tools do is `crate::assistants::tools`. Developer notes:
//! `v2/docs/dev/ai-assistants.md`.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use super::security::ClientInfo;
use super::{ApiError, AppState, auth};
use crate::assistants::tools::{self, Assistant};
use crate::assistants::{self, sign_in};

/// The version without sessions.
const MODERN: &str = "2026-07-28";
/// Those that start with `initialize`, newest first.
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// Largest request.
const MAX_BODY: usize = 1024 * 1024;
/// How long an assistant may keep the list of tools, in milliseconds.
const KEEP: u32 = 3_600_000;

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const NO_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const HEADER_MISMATCH: i32 = -32020;
const UNSUPPORTED_VERSION: i32 = -32022;

/// The endpoint.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mcp", post(serve).fallback(only_post))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

async fn only_post() -> Response {
    let mut res = ApiError::MethodNotAllowed.into_response();
    res.headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    res
}

/// Why a request gets an error instead of a result.
#[derive(Debug)]
struct Wrong {
    status: StatusCode,
    code: i32,
    message: String,
    data: Option<Value>,
}

impl Wrong {
    fn new(status: StatusCode, code: i32, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            data: None,
        }
    }

    fn bad(code: i32, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }
}

fn failed(id: &Value, w: Wrong) -> Response {
    let mut error = json!({ "code": w.code, "message": w.message });
    if let Some(data) = w.data {
        error["data"] = data;
    }
    (
        w.status,
        Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })),
    )
        .into_response()
}

async fn serve(
    State(state): State<AppState>,
    Extension(client): Extension<ClientInfo>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let host = client.host.clone();
    let mut res = answer(&state, client, &headers, &body).await;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if res.status() == StatusCode::UNAUTHORIZED {
        // Tells an app that has no key where to sign in.
        let how = sign_in::base_at(&state, host.as_deref())
            .await
            .and_then(|b| {
                HeaderValue::from_str(&format!(
                    "Bearer resource_metadata=\"{b}{}\"",
                    super::oauth::RESOURCE
                ))
                .ok()
            })
            .unwrap_or(HeaderValue::from_static("Bearer"));
        res.headers_mut().insert(header::WWW_AUTHENTICATE, how);
    }
    res
}

async fn answer(state: &AppState, client: ClientInfo, headers: &HeaderMap, body: &[u8]) -> Response {
    match assistants::enabled(&state.settings).await {
        Ok(true) => {}
        Ok(false) => {
            return ApiError::NotFound(
                "AI assistants are turned off. An administrator turns them on in Sentinel's settings."
                    .to_owned(),
            )
            .into_response();
        }
        Err(e) => return ApiError::internal(e).into_response(),
    }
    let caller = match auth::assistant(state, headers, client).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let request: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return failed(&Value::Null, Wrong::bad(PARSE_ERROR, "This is not JSON.")),
    };
    let id = request["id"].clone();
    let Some(method) = request["method"].as_str().filter(|_| request["jsonrpc"] == "2.0") else {
        return failed(
            &Value::Null,
            Wrong::bad(INVALID_REQUEST, "Send one JSON-RPC 2.0 request."),
        );
    };
    match &id {
        // Nothing to do for a notification: there is no session it is about.
        Value::Null => return StatusCode::ACCEPTED.into_response(),
        Value::String(_) | Value::Number(_) => {}
        _ => {
            return failed(
                &Value::Null,
                Wrong::bad(INVALID_REQUEST, "The id has to be a text or a number."),
            );
        }
    }
    let empty = Map::new();
    let params = request["params"].as_object().unwrap_or(&empty);
    let modern = match era(headers, method, params) {
        Ok(modern) => modern,
        Err(w) => return failed(&id, w),
    };
    let program = params
        .get("_meta")
        .and_then(|m| m["io.modelcontextprotocol/clientInfo"]["name"].as_str())
        .map(|n| n.chars().filter(|c| !c.is_control()).take(64).collect::<String>());
    let who = Assistant {
        state,
        caller: &caller,
        program: program.as_deref(),
    };
    match result(&who, method, params, modern).await {
        Ok(mut result) => {
            if modern {
                result["resultType"] = json!("complete");
                result["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": server() });
            }
            Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
        }
        Err(w) => failed(&id, w),
    }
}

fn server() -> Value {
    json!({ "name": "sentinel", "title": "Sentinel", "version": env!("CARGO_PKG_VERSION") })
}

/// A header as text; `=?base64?...?=` is decoded.
fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    let text = headers.get(name)?.to_str().ok()?.trim();
    match text.strip_prefix("=?base64?").and_then(|t| t.strip_suffix("?=")) {
        Some(encoded) => String::from_utf8(STANDARD.decode(encoded).ok()?).ok(),
        None => Some(text.to_owned()),
    }
}

/// Whether a request is of the version without sessions, and right by its
/// rules. One that says no version is of the older ones.
fn era(headers: &HeaderMap, method: &str, params: &Map<String, Value>) -> Result<bool, Wrong> {
    let meta = params.get("_meta");
    let said = meta.and_then(|m| m["io.modelcontextprotocol/protocolVersion"].as_str());
    let header = header_text(headers, "mcp-protocol-version");
    let supported: Vec<&str> = [MODERN].into_iter().chain(LEGACY).collect();
    let unsupported = |asked: &str| Wrong {
        data: Some(json!({ "supported": supported, "requested": asked })),
        ..Wrong::bad(
            UNSUPPORTED_VERSION,
            format!("Sentinel does not speak version {asked} of the protocol."),
        )
    };
    let Some(said) = said else {
        return match header.as_deref() {
            Some(MODERN) => Err(Wrong::bad(
                INVALID_PARAMS,
                "params._meta has to say io.modelcontextprotocol/protocolVersion.",
            )),
            // `initialize` agrees on the version by itself.
            Some(v) if method != "initialize" && !LEGACY.contains(&v) => Err(unsupported(v)),
            _ => Ok(false),
        };
    };
    let matches = |name: &str, header: Option<String>, body: &str| match header {
        Some(h) if h == body => Ok(()),
        Some(h) => Err(Wrong::bad(
            HEADER_MISMATCH,
            format!("Header mismatch: {name} is '{h}', and the body says '{body}'."),
        )),
        None => Err(Wrong::bad(
            HEADER_MISMATCH,
            format!("Header mismatch: {name} is missing."),
        )),
    };
    matches("MCP-Protocol-Version", header, said)?;
    if said != MODERN {
        return Err(unsupported(said));
    }
    matches("Mcp-Method", header_text(headers, "mcp-method"), method)?;
    if method == "tools/call" {
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
        matches("Mcp-Name", header_text(headers, "mcp-name"), name)?;
    }
    if !meta.is_some_and(|m| m["io.modelcontextprotocol/clientCapabilities"].is_object()) {
        return Err(Wrong::bad(
            INVALID_PARAMS,
            "params._meta has to say io.modelcontextprotocol/clientCapabilities.",
        ));
    }
    Ok(true)
}

async fn result(
    who: &Assistant<'_>,
    method: &str,
    params: &Map<String, Value>,
    modern: bool,
) -> Result<Value, Wrong> {
    match method {
        "initialize" if !modern => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked.filter(|v| LEGACY.contains(v)).unwrap_or(LEGACY[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": server(),
                "instructions": tools::INSTRUCTIONS,
            }))
        }
        "ping" if !modern => Ok(json!({})),
        "server/discover" if modern => Ok(json!({
            "supportedVersions": [MODERN],
            "capabilities": { "tools": {} },
            "instructions": tools::INSTRUCTIONS,
            "ttlMs": KEEP,
            "cacheScope": "private",
        })),
        "tools/list" => {
            let mut list = json!({ "tools": tools::list() });
            if modern {
                list["ttlMs"] = json!(KEEP);
                list["cacheScope"] = json!("private");
            }
            Ok(list)
        }
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| Wrong::bad(INVALID_PARAMS, "params.name says which tool."))?;
            let with = params.get("arguments").cloned().unwrap_or(Value::Null);
            let said = who.call(name, with).await.ok_or_else(|| {
                // In a 200: an older assistant takes any other for the end.
                Wrong::new(StatusCode::OK, INVALID_PARAMS, format!("Unknown tool: {name}"))
            })?;
            Ok(json!({
                "content": [{ "type": "text", "text": said.text }],
                "isError": said.error,
            }))
        }
        _ => Err(Wrong::new(
            if modern {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::OK
            },
            NO_METHOD,
            format!("Sentinel does not know {method}."),
        )),
    }
}
