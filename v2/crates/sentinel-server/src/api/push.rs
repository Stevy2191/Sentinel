//! Push pings: `GET` or `POST /api/v2/push/{token}`. No sign-in: the
//! token in the URL is the credential (256 random bits, stored hashed).
//! Fields come from the query string (`?status=ok&msg=...&value=...`) or a
//! JSON body. Unknown tokens answer 404 and count against the caller's
//! address; each service takes at most [`PINGS_PER_MINUTE`] pings a minute.
//! Developer notes: `v2/docs/dev/push.md`.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use super::security::ClientInfo;
use super::{ApiError, AppState};
use crate::ingest::{CheckResult, Verdict};
use crate::push::{PINGS_PER_MINUTE, PushParams, ping_output, read_ping, token_hash};

/// The `/api/v2/push` routes.
pub fn routes() -> Router<AppState> {
    Router::new().route("/{token}", get(ping).post(ping))
}

/// The answer to a ping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = PushAnswer)]
pub struct PingAnswer {
    /// The ping was recorded.
    pub recorded: bool,
    /// Why it was not (the check or its host is paused or disabled).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn unknown_token() -> ApiError {
    ApiError::NotFound("There is no push check with this URL. Copy it again from the service.".to_owned())
}

/// Fields of a JSON body: strings as they are, numbers as text.
fn body_fields(body: &[u8]) -> Result<HashMap<String, String>, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(HashMap::new());
    }
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) else {
        return Err(ApiError::BadRequest(
            "Send a JSON object such as {\"status\": \"ok\"}.".to_owned(),
        ));
    };
    Ok(map
        .into_iter()
        .filter_map(|(k, v)| match v {
            Value::String(s) => Some((k, s)),
            Value::Number(n) => Some((k, n.to_string())),
            Value::Bool(b) => Some((k, b.to_string())),
            _ => None,
        })
        .collect())
}

/// Records a ping from a cron job, backup or script.
#[utoipa::path(
    post, path = "/api/v2/push/{token}", tag = "push",
    params(
        ("token" = String, Path, description = "The service's push token (`sntp_...`)"),
        ("status" = Option<String>, Query, description = "ok (default), warning, critical, unknown, or an exit code (0 ok, 1 warning, 2 critical, 3 unknown, others critical)"),
        ("msg" = Option<String>, Query, description = "A message, at most 1,000 characters"),
        ("value" = Option<f64>, Query, description = "A number to graph"),
    ),
    request_body(content = Object, description = "The same fields as JSON (optional); also served for GET", content_type = "application/json"),
    responses(
        (status = 200, description = "Recorded, or ignored with a note", body = PingAnswer),
        (status = 400, description = "A field is wrong", body = super::ErrorBody),
        (status = 404, description = "No push check has this token", body = super::ErrorBody),
        (status = 429, description = "Too many pings, or too many unknown tokens", body = super::ErrorBody),
        (status = 503, description = "The server is too busy to record it now; try again", body = super::ErrorBody),
    )
)]
pub async fn ping(
    State(state): State<AppState>,
    client: Option<Extension<ClientInfo>>,
    Path(token): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Result<Json<PingAnswer>, ApiError> {
    let ip = client.and_then(|Extension(c)| c.ip);
    let intake = &state.push;
    if intake.miss_blocked(ip).is_some() {
        return Err(ApiError::RateLimited);
    }
    let Some(hash) = token_hash(&token) else {
        intake.miss(ip);
        return Err(unknown_token());
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let Some(target) = sentinel_store::services::by_push_token(&mut conn, &hash)
        .await
        .map_err(ApiError::internal)?
    else {
        intake.miss(ip);
        return Err(unknown_token());
    };
    if intake.ping_limited(target.id).is_some() {
        tracing::warn!(
            service = target.id,
            limit = PINGS_PER_MINUTE,
            "push pings over the limit"
        );
        return Err(ApiError::RateLimited);
    }
    let mut fields = body_fields(&body)?;
    fields.extend(query);
    let ping = read_ping(&fields).map_err(ApiError::Validation)?;
    if !target.enabled {
        return Ok(Json(PingAnswer {
            recorded: false,
            note: Some("The check or its host is paused or disabled.".to_owned()),
        }));
    }
    let Some(ingest) = &intake.ingest else {
        return Err(ApiError::Unavailable(
            "Check results are not being recorded right now.".to_owned(),
        ));
    };
    let unit = PushParams::parse(&target.params)
        .map(|p| p.unit)
        .unwrap_or_default();
    let (output, values) = ping_output(&ping, &unit);
    let at = now();
    sentinel_store::services::push_seen(&mut conn, target.id, at)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    ingest
        .submit(CheckResult {
            host_id: target.host_id,
            service: target.name,
            at,
            verdict: Verdict::Service(ping.state),
            output,
            values,
            passive: true,
        })
        .map_err(|_| {
            ApiError::Unavailable("The server is busy. Try the ping again in a moment.".to_owned())
        })?;
    Ok(Json(PingAnswer {
        recorded: true,
        note: None,
    }))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_bodies() {
        let f = body_fields(br#"{"status": "warning", "value": 12.5, "ok": true, "list": [1]}"#)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(f.get("status").map(String::as_str), Some("warning"));
        assert_eq!(f.get("value").map(String::as_str), Some("12.5"));
        assert!(!f.contains_key("list"));
        assert!(body_fields(b"  ").is_ok_and(|f| f.is_empty()));
        assert!(body_fields(b"[1]").is_err());
        assert!(body_fields(b"status=ok").is_err());
    }
}
