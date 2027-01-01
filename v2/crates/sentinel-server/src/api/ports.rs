//! Ports of a device and everything that was read from it (phase 3, D1).
//! Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::interfaces::{self, Interface};
use sentinel_store::neighbors::{self, Neighbor};
use sentinel_store::{device_values, port_traffic, services, status};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::{GraphParams, GraphView, HostRef, hours, lines};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::devices;
use crate::devices::neighbors::short;
use crate::folders::resolve::PORT_ROLES;
use crate::rules::Evaluator;

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/ports", get(ports))
        .route("/{id}/ports/months", get(months))
        .route("/{id}/ports/{port}/graph", get(graph))
        .route("/{id}/ports/{port}/role", put(set_role))
        .route("/{id}/neighbors", get(neighbors))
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
    /// Since when it is down (Unix seconds).
    pub down_since: Option<i64>,
    /// What it is for: `uplink` (toward the core), `network_link` (to another
    /// switch or router), `wan` (to the internet), `server`, `access_point`,
    /// `phone`, `access` or `unused`.
    pub role: String,
    /// Why, in words; empty when nothing says otherwise.
    pub role_reason: String,
    /// A person chose it, so it does not change by itself.
    pub role_set: bool,
    /// The id of the bundle it is part of.
    pub bundle: Option<i64>,
    /// The speed it has when nothing is wrong (bits per second).
    pub usual_speed_bps: Option<i64>,
    /// The id of its check; `null` when it is not watched.
    pub service_id: Option<i64>,
    /// How much goes through now, by metric: `port.in` and `port.out` in
    /// bits per second, `port.in_used` and `port.out_used` in percent of its
    /// speed, `port.errors` and `port.discards` per second. Of its optic:
    /// `port.light_in` and `port.light_out` in dBm and `port.optic_temp` in
    /// °C, each with the limits of its maker as `_low` and `_high`, or
    /// `port.light_in_needs`, what its kind needs, when it gives none; and
    /// `port.poe_power`, the watts it gives. What is not known is not here.
    pub values: BTreeMap<String, f64>,
    /// Power over Ethernet: `on`, `waiting` (nothing takes power), `off`,
    /// `fault` or `test`; `null` when the device does not say.
    pub poe: Option<String>,
    /// When they were read (Unix seconds).
    pub read_at: Option<i64>,
}

/// Values that a port does not always have, and how much older than the
/// others they may be (seconds): they are read every five minutes, and
/// written every ten when they stay the same.
const EXTRAS: [&str; 3] = ["port.light_", "port.optic_", "port.poe"];
const STALE: i64 = 1800;

fn not_found() -> ApiError {
    ApiError::NotFound("The host was not found.".to_owned())
}

/// Fails when the caller may not see the host.
pub(super) async fn seen(conn: &mut PgConnection, caller: &Caller, host: i64) -> Result<(), ApiError> {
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
        down_since: i.down_since,
        role: i.role,
        role_reason: i.role_reason,
        role_set: i.role_set,
        bundle: i.bundle_id,
        usual_speed_bps: i.usual_speed_bps,
        service_id: None,
        values: BTreeMap::new(),
        poe: None,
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
    for s in services::for_host(&mut conn, id)
        .await
        .map_err(ApiError::internal)?
    {
        let port = devices::port_id(&s.params).filter(|_| s.kind == "snmp");
        if let Some(n) = port.and_then(|p| place.get(&p.to_string())) {
            all[*n].service_id = Some(s.id);
        }
    }
    let kept = device_values::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let last = kept.iter().map(|v| v.at).max().unwrap_or_default();
    for v in kept {
        // An optic that was taken out leaves its last values behind.
        if v.at < last - STALE && EXTRAS.iter().any(|m| v.metric.starts_with(m)) {
            continue;
        }
        let at = place.get(&v.instance).filter(|_| v.metric.starts_with("port."));
        if let (Some(n), Some(value)) = (at, v.value) {
            let p = &mut all[*n];
            p.read_at = p.read_at.max(Some(v.at));
            p.values.insert(v.metric, value);
        } else if let (Some(n), "port.poe") = (at, v.metric.as_str()) {
            all[*n].poe = v.text;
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

/// Ports in one sum: a year of 5-minute averages of each is read for it.
const MAX_TOGETHER: usize = 12;

/// Which ports.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MonthsParams {
    /// Up to 12 ids, as in `12,15`. Several are added up. A bundle counts
    /// what its ports carry, so ask for one or the other.
    pub ports: String,
}

/// What went through ports in a month.
#[derive(Debug, Serialize, ToSchema)]
pub struct PortMonth {
    /// `2026-12`.
    pub month: String,
    /// 95 percent of the 5-minute averages are at or below this (bits per
    /// second), as internet providers bill.
    pub in_p95: Option<f64>,
    /// The same for what went out.
    pub out_p95: Option<f64>,
    /// Bytes that came in.
    pub in_bytes: Option<f64>,
    /// Bytes that went out.
    pub out_bytes: Option<f64>,
    /// How much of the month, up to now, was measured: 0 to 1. The bytes
    /// are those of the time that was.
    pub measured: f64,
}

/// Traffic by month.
#[derive(Debug, Serialize, ToSchema)]
pub struct PortMonths {
    /// The time zone in which months begin: that of the host.
    pub time_zone: String,
    /// At most 12, the latest first.
    pub months: Vec<PortMonth>,
}

/// The 95th percentile and the total of one or more ports, by month.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/ports/months", tag = "devices",
    params(("id" = i64, Path, description = "Host id"), MonthsParams),
    responses((status = 200, body = PortMonths), (status = 400, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn months(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<MonthsParams>, QueryRejection>,
) -> Result<Json<PortMonths>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut ports: Vec<i64> = p
        .ports
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| ApiError::BadRequest("ports must be numbers with commas between them.".to_owned()))?;
    ports.sort_unstable();
    ports.dedup();
    if ports.len() > MAX_TOGETHER {
        return Err(ApiError::BadRequest(format!(
            "ports can be at most {MAX_TOGETHER}."
        )));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let time_zone = Evaluator::load(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .value(id, "time_zone")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "UTC".to_owned());
    let months = port_traffic::months(&mut conn, id, &ports, &time_zone)
        .await
        .map_err(ApiError::internal)?;
    let view = |m: port_traffic::Month| PortMonth {
        month: m.month,
        in_p95: m.in_p95,
        out_p95: m.out_p95,
        in_bytes: m.in_bytes,
        out_bytes: m.out_bytes,
        measured: m.measured,
    };
    Ok(Json(PortMonths {
        time_zone,
        months: months.into_iter().map(view).collect(),
    }))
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

/// What a port is for.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RoleRequest {
    /// As in a port; `null` leaves it to Sentinel, which finds out within
    /// five minutes.
    pub role: Option<String>,
}

/// Says what a port is for, or leaves it to Sentinel again.
#[utoipa::path(put, path = "/api/v2/hosts/{id}/ports/{port}/role", tag = "devices",
    params(("id" = i64, Path, description = "Host id"), ("port" = i64, Path, description = "Port id")),
    request_body = RoleRequest,
    responses((status = 200, body = Port), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn set_role(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, number)): Path<(i64, i64)>,
    ApiJson(body): ApiJson<RoleRequest>,
) -> Result<Json<Port>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    if body.role.as_deref().is_some_and(|r| !PORT_ROLES.contains(&r)) {
        return Err(ApiError::BadRequest(format!(
            "A port is one of: {}.",
            PORT_ROLES.join(", ")
        )));
    }
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let one = async |conn: &mut PgConnection| {
        let all = interfaces::list(conn, id).await.map_err(ApiError::internal)?;
        all.into_iter()
            .find(|p| p.id == number)
            .ok_or_else(|| ApiError::NotFound("The port was not found.".to_owned()))
    };
    let was = one(&mut tx).await?;
    let role = |p: &Interface| json!({"host_id": id, "port": p.seen.name, "role": p.role, "by": if p.role_set {"person"} else {"sentinel"}});
    // Leaving it to Sentinel when it already is changes nothing.
    if body.role.is_some() || was.role_set {
        interfaces::set_role(&mut tx, number, body.role.as_deref())
            .await
            .map_err(ApiError::internal)?;
    }
    let now = one(&mut tx).await?;
    let check = services::for_host(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|s| s.kind == "snmp" && devices::port_id(&s.params) == Some(number))
        .map(|s| s.id);
    audit::record_change(
        &mut tx,
        &caller.actor(),
        &caller.origin(),
        &Change {
            object_type: "port",
            object_id: &number.to_string(),
            action: ChangeAction::Update,
            before: Some(role(&was)),
            after: Some(role(&now)),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    let mut now = port(now);
    now.service_id = check;
    Ok(Json(now))
}

/// A port, as others point to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PortRef {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
}

/// What is on the other end of a port. All text is from devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NeighborView {
    /// The port of this device; `null` when it did not say.
    pub port: Option<PortRef>,
    /// What the neighbor calls itself; an id when it has no name.
    pub name: String,
    /// The host in Sentinel that it is, when the caller may see it.
    pub host: Option<HostRef>,
    /// It is a host in Sentinel, also when the caller may not see which.
    pub in_sentinel: bool,
    /// Its port, by the name we know or else as it says it.
    pub its_port: String,
    /// Its port in Sentinel, when the caller may see the host.
    pub its_port_id: Option<i64>,
    /// `switch`, `router`, `access_point`, `phone`, `server` or `other`.
    pub kind: String,
    /// What it says it is.
    pub description: String,
    /// Its model, when the caller may see the host.
    pub model: Option<String>,
    /// Its address.
    pub address: Option<String>,
    /// How we know: `lldp`, `cdp` or both.
    pub told_by: Vec<String>,
    /// Since when it is there (Unix seconds).
    pub first_seen: i64,
    /// When it was heard last (Unix seconds).
    pub last_seen: i64,
    /// It is not there any more.
    pub gone: bool,
}

/// Several ports that work as one.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Bundle {
    /// The bundle, which is a port too.
    pub port: PortRef,
    /// Where it leads.
    pub to: Option<HostRef>,
    /// What that calls itself.
    pub to_name: Option<String>,
    /// The bundle on the other end.
    pub to_port: Option<String>,
    /// Its ports.
    pub ports: Vec<BundlePort>,
    /// What the ports that are up can carry (bits per second).
    pub speed_bps: i64,
    /// What it could carry with all ports up, as far as their speed is known.
    pub full_speed_bps: i64,
}

/// A port of a bundle.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct BundlePort {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// It is up.
    pub up: bool,
}

/// What is around a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct Neighbors {
    /// Its bundles.
    pub bundles: Vec<Bundle>,
    /// Its neighbors by port, those that are gone too for 90 days.
    pub neighbors: Vec<NeighborView>,
}

/// One entry for each neighbor, though it told us in two ways.
fn views(all: Vec<Neighbor>, ports: &BTreeMap<i64, String>, sees: &dyn Fn(i64) -> bool) -> Vec<NeighborView> {
    let mut out: Vec<(Option<i64>, String, NeighborView)> = Vec::new();
    for n in all {
        let bare = short(&n.name);
        let same = out.iter_mut().find(|(peer, name, v)| {
            v.port.as_ref().map(|p| p.id) == n.interface_id
                && v.gone == n.gone
                && !v.told_by.contains(&n.protocol)
                && (n.peer_id.is_some() && *peer == n.peer_id || !bare.is_empty() && *name == bare)
        });
        let visible = n.peer_folder.is_some_and(sees);
        if let Some((_, _, v)) = same {
            v.first_seen = v.first_seen.min(n.first_seen);
            v.last_seen = v.last_seen.max(n.last_seen);
            v.address = v
                .address
                .take()
                .or_else(|| n.address.map(|a| a.addr().to_string()));
            // "Cisco C9500-16X" says more than the version of its software.
            if n.protocol == "cdp" && !n.description.is_empty() {
                v.description = n.description;
            }
            v.told_by.push(n.protocol);
            continue;
        }
        let port = n.interface_id.and_then(|id| {
            Some(PortRef {
                id,
                name: ports.get(&id)?.clone(),
            })
        });
        let said = if n.port.is_empty() { &n.port_label } else { &n.port };
        out.push((
            n.peer_id,
            bare,
            NeighborView {
                port,
                name: if n.name.is_empty() { n.key } else { n.name },
                host: n
                    .peer_id
                    .zip(n.peer)
                    .filter(|_| visible)
                    .map(|(id, name)| HostRef { id, name }),
                in_sentinel: n.peer_id.is_some(),
                its_port: n.peer_port.filter(|_| visible).unwrap_or_else(|| said.clone()),
                its_port_id: n.peer_port_id.filter(|_| visible),
                kind: n.kind,
                description: n.description,
                model: n.peer_model.filter(|m| visible && !m.is_empty()),
                address: n.address.map(|a| a.addr().to_string()),
                told_by: vec![n.protocol],
                first_seen: n.first_seen,
                last_seen: n.last_seen,
                gone: n.gone,
            },
        ));
    }
    out.into_iter().map(|(_, _, v)| v).collect()
}

/// What a device hears on its ports, and its bundles.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/neighbors", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Neighbors), (status = 404, body = super::ErrorBody)))]
pub async fn neighbors(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Neighbors>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let ports = interfaces::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let all = neighbors::list(&mut conn, id).await.map_err(ApiError::internal)?;
    let theirs: BTreeMap<i64, String> = all
        .iter()
        .filter_map(|n| Some((n.interface_id?, n.peer_bundle.clone()?)))
        .collect();
    let names = ports.iter().map(|p| (p.id, p.seen.name.clone())).collect();
    let neighbors = views(all, &names, &|f| caller.access.scope.sees_folder(f));
    let bundles = ports
        .iter()
        .filter(|p| p.seen.kind == interfaces::Kind::Bundle && !p.gone)
        .map(|b| {
            let mine: Vec<&Interface> = ports
                .iter()
                .filter(|p| p.bundle_id == Some(b.id) && !p.gone)
                .collect();
            let end = neighbors.iter().find(|n| {
                let at = n.port.as_ref().map(|p| p.id);
                !n.gone && at.is_some_and(|at| at == b.id || mine.iter().any(|p| p.id == at))
            });
            let up = |p: &&Interface| p.seen.oper_status == "up";
            let speed = |all: Vec<&Interface>| all.iter().filter_map(|p| p.seen.speed_bps).sum();
            let most = mine
                .iter()
                .filter_map(|p| p.seen.speed_bps)
                .max()
                .unwrap_or_default();
            let full: i64 = mine
                .iter()
                .map(|p| p.seen.speed_bps.filter(|s| *s > 0).unwrap_or(most))
                .sum();
            Bundle {
                port: PortRef {
                    id: b.id,
                    name: b.seen.name.clone(),
                },
                to: end.and_then(|e| e.host.clone()),
                to_name: end.map(|e| e.name.clone()),
                to_port: end
                    .filter(|e| e.host.is_some())
                    .and_then(|e| theirs.get(&e.port.as_ref()?.id).cloned()),
                speed_bps: speed(mine.iter().copied().filter(up).collect()),
                full_speed_bps: full,
                ports: mine
                    .iter()
                    .map(|p| BundlePort {
                        id: p.id,
                        name: p.seen.name.clone(),
                        up: up(p),
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(Json(Neighbors { bundles, neighbors }))
}
