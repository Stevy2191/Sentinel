//! TLS certificates that scans found (phase 4, E8). Developer notes:
//! `v2/docs/dev/discovery.md`.

use std::collections::HashMap;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::certificates::{self as store, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::auth::Caller;
use super::discovery::need;
use super::found::{NotAdded, few, in_words};
use super::{ApiError, ApiJson, AppState};
use crate::credentials::Named;
use crate::services::{ServiceInput, Services};

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/discovery/certificates", get(list))
        .route("/discovery/certificates/watch", post(watch))
}

/// A certificate that a scan found. Its text comes from the network.
#[derive(Debug, Serialize, ToSchema)]
pub struct CertificateView {
    /// Id.
    pub id: i64,
    /// Where.
    pub address: String,
    /// On which port.
    pub port: i32,
    /// The host with this address.
    pub host: Option<Named>,
    /// The host has a check for it.
    pub watched: bool,
    /// The name it was asked for: that of the host, or its address.
    pub name: String,
    /// Whom it is for, as it says.
    pub subject: String,
    /// Who signed it.
    pub issuer: String,
    /// DNS names and addresses it is for.
    pub names: Vec<String>,
    /// When it ends (Unix seconds).
    pub not_after: i64,
    /// Such as `RSA 2048`.
    pub key: String,
    /// What is weak about it, in words.
    pub weak: Vec<String>,
    /// It signed itself.
    pub self_signed: bool,
    /// Why it is not trusted for that name.
    pub problem: Option<String>,
    /// When it was seen last (Unix seconds).
    pub last_seen: i64,
}

impl From<Row> for CertificateView {
    fn from(r: Row) -> Self {
        let c = r.is;
        Self {
            id: r.id,
            address: c.address,
            port: c.port,
            host: r.host.map(|(id, name)| Named { id, name }),
            watched: r.watched,
            name: c.name,
            subject: c.subject,
            issuer: c.issuer,
            names: c.names,
            not_after: c.not_after,
            key: c.key,
            weak: c.weak,
            self_signed: c.self_signed,
            problem: c.problem,
            last_seen: r.last_seen,
        }
    }
}

/// The certificates that scans found, the one that ends first on top.
#[utoipa::path(get, path = "/api/v2/discovery/certificates", tag = "discovery",
    responses((status = 200, body = [CertificateView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<CertificateView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::found(&mut conn, None).await.map_err(ApiError::internal)?;
    Ok(Json(all.into_iter().map(CertificateView::from).collect()))
}

/// Certificates to watch.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchRequest {
    /// 100 at most.
    pub ids: Vec<i64>,
}

/// What became of them.
#[derive(Debug, Serialize, ToSchema)]
pub struct WatchReply {
    /// So many have a check now.
    pub added: usize,
    /// The others.
    pub failed: Vec<NotAdded>,
}

/// Gives hosts a check of the certificates that were found on them. One
/// that is not trusted is watched for its end alone.
#[utoipa::path(post, path = "/api/v2/discovery/certificates/watch", tag = "discovery", request_body = WatchRequest,
    responses((status = 200, body = WatchReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn watch(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<WatchRequest>,
) -> Result<Json<WatchReply>, ApiError> {
    need(&caller)?;
    few(body.ids.len())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let rows = store::found(&mut conn, Some(&body.ids))
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let mut rows: HashMap<i64, Row> = rows.into_iter().map(|r| (r.id, r)).collect();
    let services = Services::new(state.store.clone(), state.settings.key_ring());
    let mut out = WatchReply {
        added: 0,
        failed: Vec::new(),
    };
    for id in body.ids {
        let mut failed = |error: &str| {
            out.failed.push(NotAdded {
                id,
                error: error.to_owned(),
            });
        };
        let Some(r) = rows.remove(&id) else {
            failed("It is not in the list any more.");
            continue;
        };
        let Some((host, _)) = r.host else {
            failed("Nothing at this address is a host yet. Add it first.");
            continue;
        };
        if r.watched {
            failed("It is watched already.");
            continue;
        }
        let name = if r.is.port == 443 {
            "Certificate".to_owned()
        } else {
            format!("Certificate (port {})", r.is.port)
        };
        let input: ServiceInput = serde_json::from_value(json!({
            "name": name, "kind": "tls",
            "params": { "port": r.is.port, "check_chain": r.is.problem.is_none() },
        }))
        .map_err(ApiError::internal)?;
        let made = services
            .create(
                &caller.access.scope,
                host,
                &input,
                &caller.actor(),
                &caller.origin(),
            )
            .await;
        match made {
            Ok(_) => out.added += 1,
            Err(e) => failed(&in_words(super::services::service_error(e))?),
        }
    }
    if out.added > 0 {
        super::services::nudge(&state).await;
    }
    Ok(Json(out))
}
