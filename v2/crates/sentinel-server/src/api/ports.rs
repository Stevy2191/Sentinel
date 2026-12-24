//! Ports of a device and everything that was read from it (phase 3, D1).
//! Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::interfaces::{self, Interface};
use sentinel_store::{device_values, status};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::status::{GraphParams, GraphView, hours, lines};
use super::{ApiError, AppState};

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/ports", get(ports))
        .route("/{id}/ports/{port}/graph", get(graph))
        .route("/{id}/values", get(values))
}

/// A port of a device. Its names and its description are text from the
/// device.
#[derive(Debug, Serialize, ToSchema)]
pub struct Port {
    /// Its id, which stays when the device gives it another number.
    pub id: i64,
    /// Short name (`ifName`).
    pub name: String,
    /// Long name (`ifDescr`).
    pub long_name: String,
    /// What people wrote on the device (`ifAlias`).
    pub description: String,
    /// `physical`, `bundle` or `virtual` (VLANs, tunnels).
    pub kind: String,
    /// Its number now (`ifIndex`); `null` when the port is gone.
    pub number: Option<i64>,
    /// The device does not have it any more.
    pub gone: bool,
    /// MAC address.
    pub mac: Option<String>,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// `half` or `full`.
    pub duplex: Option<String>,
    /// The VLAN of what comes in without a tag.
    pub vlan: Option<i32>,
    /// Those it carries with a tag, as in `10,20-30`; empty when none.
    pub tagged_vlans: String,
    /// `up`, `down`, `testing` or `unknown`; `down` is on purpose.
    pub admin_status: String,
    /// `up`, `down`, `testing`, `unknown`, `dormant`, `not_present` or
    /// `lower_layer_down`.
    pub oper_status: String,
    /// How much goes through now, by metric: `port.in` and `port.out` in
    /// bits per second, `port.in_used` and `port.out_used` in percent of its
    /// speed, `port.errors` and `port.discards` per second. What is not
    /// known is not here.
    pub values: BTreeMap<String, f64>,
    /// When they were read (Unix seconds).
    pub read_at: Option<i64>,
}

fn not_found() -> ApiError {
    ApiError::NotFound("The host was not found.".to_owned())
}

/// Fails when the caller may not see the host.
async fn seen(conn: &mut PgConnection, caller: &Caller, host: i64) -> Result<(), ApiError> {
    sentinel_store::hosts::get(&mut *conn, host, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .map(|_| ())
        .ok_or_else(not_found)
}

fn port(i: Interface) -> Port {
    let s = i.seen;
    Port {
        id: i.id,
        name: s.name,
        long_name: s.long_name,
        description: s.description,
        kind: s.kind.as_str().to_owned(),
        number: (!i.gone).then_some(s.if_index),
        gone: i.gone,
        mac: s.mac,
        speed_bps: s.speed_bps,
        duplex: s.duplex,
        vlan: s.vlan,
        tagged_vlans: s.tagged_vlans,
        admin_status: s.admin_status,
        oper_status: s.oper_status,
        values: BTreeMap::new(),
        read_at: None,
    }
}

/// The ports of a device in the order of the device, those that are gone
/// last.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/ports", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [Port]), (status = 404, body = super::ErrorBody)))]
pub async fn ports(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Port>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let mut all: Vec<Port> = interfaces::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(port)
        .collect();
    let place: BTreeMap<String, usize> = all
        .iter()
        .enumerate()
        .map(|(n, p)| (p.id.to_string(), n))
        .collect();
    for v in device_values::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?
    {
        let at = place.get(&v.instance).filter(|_| v.metric.starts_with("port."));
        if let (Some(n), Some(value)) = (at, v.value) {
            let p = &mut all[*n];
            p.read_at = p.read_at.max(Some(v.at));
            p.values.insert(v.metric, value);
        }
    }
    Ok(Json(all))
}

/// Recent traffic, errors and discards of a port.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/ports/{port}/graph", tag = "devices",
    params(("id" = i64, Path, description = "Host id"),
           ("port" = i64, Path, description = "Port id"), GraphParams),
    responses((status = 200, body = GraphView), (status = 400, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn graph(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, port)): Path<(i64, i64)>,
    params: Result<Query<GraphParams>, QueryRejection>,
) -> Result<Json<GraphView>, ApiError> {
    let hours = hours(params)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let of = status::device_series(&mut conn, id, &port.to_string())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(lines(&mut conn, of, hours).await?))
}

/// One value of a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceValueView {
    /// What it is, as in `port.in`.
    pub metric: String,
    /// Which one: the id of a port, or the name of a sensor.
    pub instance: String,
    /// What people call that one.
    pub label: String,
    /// Unit.
    pub unit: String,
    /// How it is now, when it is a number.
    pub value: Option<f64>,
    /// How it is now, when it is a word.
    pub text: Option<String>,
    /// The lowest of the last 24 hours.
    pub low: Option<f64>,
    /// The highest of the last 24 hours.
    pub high: Option<f64>,
    /// When it was read (Unix seconds).
    pub at: i64,
}

/// Everything that is read from a device, as it is now.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/values", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [DeviceValueView]), (status = 404, body = super::ErrorBody)))]
pub async fn values(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<DeviceValueView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let all = device_values::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let view = |v: device_values::DeviceValue| DeviceValueView {
        metric: v.metric,
        instance: v.instance,
        label: v.label,
        unit: v.unit,
        value: v.value,
        text: v.text,
        low: v.low,
        high: v.high,
        at: v.at,
    };
    Ok(Json(all.into_iter().map(view).collect()))
}
