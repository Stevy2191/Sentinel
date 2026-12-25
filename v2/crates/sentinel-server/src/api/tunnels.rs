//! `GET /api/v2/hosts/{id}/tunnels` (phase 4, F6): the VPN tunnels of a
//! firewall. Checks of them are added through its offers. Developer notes:
//! `v2/docs/dev/vpn-tunnels.md`.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::{hosts, tunnels};
use serde::Serialize;
use utoipa::ToSchema;

use super::auth::Caller;
use super::status::HostRef;
use super::{ApiError, AppState};

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/tunnels", get(list))
}

/// A site-to-site VPN tunnel.
#[derive(Debug, Serialize, ToSchema)]
pub struct VpnTunnel {
    /// Name on the device (untrusted text); also `instance` in its offers.
    pub name: String,
    /// `up`, `partly` or `down`.
    pub state: String,
    /// The same in words, with which parts are down.
    pub says: String,
    /// When that was read (Unix seconds).
    pub at: i64,
    /// Address of the other end.
    pub gateway: Option<String>,
    /// The host in Sentinel that is the other end: one with that address, or
    /// one that tells of the same tunnel. Null when you may not see it.
    pub peer: Option<HostRef>,
    /// The networks behind the other end; `0.0.0.0/0` is all.
    pub networks: Vec<String>,
    /// Bits per second that come in.
    pub bps_in: Option<f64>,
    /// Bits per second that go out.
    pub bps_out: Option<f64>,
    /// The check of it; null when nobody is told when it goes down.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// Since when it is like this (Unix seconds); only with a check.
    pub since: Option<i64>,
    /// In and out together over the last 24 hours: Unix seconds, bits per
    /// second.
    pub traffic: Vec<(i64, f64)>,
}

/// The site-to-site VPN tunnels of a firewall. Empty for other devices.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/tunnels", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Vec<VpnTunnel>), (status = 404, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<VpnTunnel>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let scope = &caller.access.scope;
    hosts::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    let all = tunnels::list(&mut conn, id).await.map_err(ApiError::internal)?;
    if all.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let peers = tunnels::peers(&mut conn, id).await.map_err(ApiError::internal)?;
    let traffic = tunnels::traffic(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let view = |t: tunnels::Tunnel| VpnTunnel {
        state: match t.word.as_str() {
            "Up" => "up",
            "Down" => "down",
            _ => "partly",
        }
        .to_owned(),
        says: t.word,
        at: t.at,
        gateway: t.gateway,
        peer: peers
            .iter()
            .find(|p| p.tunnel == t.name && scope.sees_folder(p.folder_id))
            .map(|p| HostRef {
                id: p.host_id,
                name: p.host.clone(),
            }),
        networks: t
            .networks
            .iter()
            .flat_map(|n| n.split(", "))
            .map(str::to_owned)
            .collect(),
        bps_in: t.bps_in,
        bps_out: t.bps_out,
        service_id: t.service_id,
        service_state: t.service_state,
        since: t.since.filter(|_| t.status.is_some()),
        traffic: traffic
            .iter()
            .filter(|x| x.tunnel == t.name)
            .map(|x| (x.at, x.bps))
            .collect(),
        name: t.name,
    };
    Ok(Json(all.into_iter().map(view).collect()))
}
