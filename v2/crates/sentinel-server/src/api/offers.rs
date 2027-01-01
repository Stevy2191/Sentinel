//! What a device offers to be watched, against what is watched (phase 3,
//! C3): `/api/v2/hosts/{id}/offers`, and `/api/v2/devices/changes` for the
//! hosts where there is something to decide. `/api/v2/devices/offers` ignores
//! the same on several hosts. Developer notes:
//! `v2/docs/dev/devices.md`.

use std::collections::BTreeSet;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{Actor, AuditEvent, Origin, Outcome};
use sentinel_store::{device_offers as saved, hosts, services};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::services::service_error;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::devices;
use crate::host_groups::HostGroups;
use crate::services::{ServiceInput, ServiceKind, Services};

/// Things decided at once, at most.
const MOST: usize = 500;
/// Hosts changed at once, at most.
const HOSTS: usize = 2_000;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/devices/changes", get(changed))
        .route("/devices/offers", post(decide_on_several))
}

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/offers", get(list).post(decide))
        .route("/{id}/offers/elsewhere", get(elsewhere))
}

/// What a device offers.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceOffers {
    /// Everything of its health, by name. Its ports are in `/ports`.
    pub offers: Vec<DeviceOffer>,
    /// Checks of parts, sensors and ports that are not there any more. They
    /// start again by themselves when it comes back.
    pub gone: Vec<GoneCheck>,
}

/// Something of a device that can be watched.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceOffer {
    /// The kind of a check of it: `snmp`, `agent` for what the host's agent
    /// reports, or `media` for what a media server says.
    pub kind: String,
    /// Metric; with `instance` it is the value in `/values`.
    pub metric: String,
    /// Which one; empty when there is one.
    pub instance: String,
    /// What a check of it is called at first. It can have text from the device.
    pub name: String,
    /// The settings of a check of it.
    #[schema(value_type = Object)]
    pub params: serde_json::Value,
    /// `watch`, `graph` or `offer`, as in `/devices/detect`.
    pub recommend: String,
    /// `watched`; `new`: worth watching, and nobody has decided about it yet;
    /// `ignored`; `gone`: the device does not have it any more; `available`.
    pub status: String,
    /// The check of it.
    pub service_id: Option<i64>,
    /// When it was there first (Unix seconds).
    pub first_seen: i64,
    /// Since when it is gone (Unix seconds).
    pub gone_at: Option<i64>,
    /// Who does not want to hear of it, and why.
    pub ignored: Option<Ignored>,
}

/// That someone ignored it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Ignored {
    /// Who.
    pub by: String,
    /// When (Unix seconds).
    pub at: i64,
    /// Why; may be empty.
    pub reason: String,
}

/// A check of something that is gone.
#[derive(Debug, Serialize, ToSchema)]
pub struct GoneCheck {
    /// The check. Delete it, or leave it for when the thing comes back.
    pub service_id: i64,
    /// Its name.
    pub name: String,
    /// Since when (Unix seconds).
    pub since: i64,
}

/// One of the offers.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OfferKey {
    /// `snmp` when left out, `agent`, `media` or `virt`.
    #[serde(default = "over_snmp")]
    pub kind: String,
    /// Metric.
    pub metric: String,
    /// Which one.
    #[serde(default)]
    pub instance: String,
}

/// What to do with offers. All of it is done, or nothing.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct OfferDecision {
    /// Add a check for each of these.
    pub watch: Vec<OfferKey>,
    /// Do not show these as new.
    pub ignore: Vec<OfferKey>,
    /// Why they are ignored.
    #[schema(max_length = 500)]
    pub reason: String,
    /// Do not ignore these any more.
    pub restore: Vec<OfferKey>,
}

/// The same decision for several hosts.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeveralDecision {
    /// The hosts, 2,000 at most. One that does not offer it is left as it is.
    pub hosts: Vec<i64>,
    /// What it is about.
    pub offer: OfferKey,
    /// `true` ignores it, `false` ends that.
    pub ignore: bool,
    /// Why it is ignored.
    #[serde(default)]
    #[schema(max_length = 500)]
    pub reason: String,
}

/// Other hosts that offer the same.
#[derive(Debug, Serialize, ToSchema)]
pub struct OfferedElsewhere {
    /// Those where it is not ignored, has no check of its own, and the caller
    /// may change that.
    pub hosts: Vec<i64>,
}

/// A host whose device changed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChangedDevice {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Things worth watching that nobody has decided about.
    pub new: i64,
    /// Checks of things that are gone.
    pub gone: i64,
}

fn over_snmp() -> String {
    saved::SNMP.to_owned()
}

impl From<saved::Offer> for DeviceOffer {
    fn from(o: saved::Offer) -> Self {
        let status = if o.gone_at.is_some() {
            "gone"
        } else if o.service_id.is_some() {
            "watched"
        } else if o.ignored_at.is_some() {
            "ignored"
        } else if o.is_new {
            "new"
        } else {
            "available"
        };
        let (by, reason) = (o.ignored_by.unwrap_or_default(), o.ignored_reason);
        Self {
            params: devices::health_params(&o.metric, &o.instance),
            kind: o.kind,
            metric: o.metric,
            instance: o.instance,
            name: o.name,
            recommend: o.recommend,
            status: status.to_owned(),
            service_id: o.service_id,
            first_seen: o.first_seen,
            gone_at: o.gone_at,
            ignored: o.ignored_at.map(|at| Ignored { by, at, reason }),
        }
    }
}

async fn all(conn: &mut sqlx::PgConnection, host: i64) -> Result<DeviceOffers, ApiError> {
    let offers = saved::list(conn, host).await.map_err(ApiError::internal)?;
    let gone = saved::gone(conn, host).await.map_err(ApiError::internal)?;
    Ok(DeviceOffers {
        offers: offers.into_iter().map(DeviceOffer::from).collect(),
        gone: gone
            .into_iter()
            .map(|g| GoneCheck {
                service_id: g.service_id,
                name: g.name,
                since: g.since,
            })
            .collect(),
    })
}

/// What a host's device offers to be watched, and what became of it. Empty
/// until it was read over SNMP once.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/offers", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = DeviceOffers), (status = 404, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<DeviceOffers>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    hosts::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    all(&mut conn, id).await.map(Json)
}

fn why(reason: &str) -> Result<&str, ApiError> {
    let reason = reason.trim();
    if reason.chars().count() > 500 {
        return Err(field_error("reason", "At most 500 characters."));
    }
    Ok(reason)
}

fn find<'a>(offers: &'a [saved::Offer], k: &OfferKey) -> Option<&'a saved::Offer> {
    offers
        .iter()
        .find(|o| (&o.kind, &o.metric, &o.instance) == (&k.kind, &k.metric, &k.instance))
}

/// Ignores offers of a host, ends that for others, and writes both down.
async fn leave(
    tx: &mut sqlx::PgConnection,
    (actor, origin): (&Actor, &Origin),
    host: i64,
    offers: &[saved::Offer],
    ignore: &[OfferKey],
    restore: &[OfferKey],
    reason: &str,
) -> Result<(), ApiError> {
    let keys = |kind: &str| -> Vec<saved::Key> {
        let of = ignore.iter().filter(|k| k.kind == kind);
        of.map(|k| (k.metric.clone(), k.instance.clone())).collect()
    };
    let mut ignored = Vec::new();
    for kind in [saved::SNMP, saved::AGENT, saved::MEDIA, saved::VIRT] {
        let names = saved::ignore(tx, host, kind, &keys(kind), &actor.name, reason).await;
        ignored.extend(names.map_err(ApiError::internal)?);
    }
    let mut restored = Vec::new();
    for key in restore {
        if let Some(o) = find(offers, key).filter(|o| o.ignored_at.is_some()) {
            saved::decided(tx, host, &o.kind, &o.metric, &o.instance)
                .await
                .map_err(ApiError::internal)?;
            restored.push(&o.name);
        }
    }
    for (action, names) in [
        ("device.offers_ignore", json!(ignored)),
        ("device.offers_restore", json!(restored)),
    ] {
        if names.as_array().is_some_and(|n| !n.is_empty()) {
            let event = AuditEvent {
                action,
                outcome: Outcome::Success,
                target: Some(("host", &host.to_string())),
                detail: json!({"names": names, "reason": reason}),
            };
            sentinel_store::audit::audit(tx, actor, origin, &event)
                .await
                .map_err(ApiError::internal)?;
        }
    }
    Ok(())
}

/// The other hosts that offer the same, to decide there too.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/offers/elsewhere", tag = "devices",
    params(("id" = i64, Path, description = "Host id"),
           ("kind" = Option<String>, Query, description = "`snmp` when left out, or `agent`"),
           ("metric" = String, Query, description = "Metric"),
           ("instance" = Option<String>, Query, description = "Which one")),
    responses((status = 200, body = OfferedElsewhere), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn elsewhere(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(key): Query<OfferKey>,
) -> Result<Json<OfferedElsewhere>, ApiError> {
    let edit = Permission::InventoryEdit;
    caller.require_on_host(&state.store, edit, id).await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let found = saved::elsewhere(&mut conn, id, &key.kind, &key.metric, &key.instance)
        .await
        .map_err(ApiError::internal)?;
    let members = HostGroups::membership(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    let mine = found.into_iter().filter(|h| {
        caller.access.scope.sees_folder(h.folder_id) && caller.access.allows_host(edit, h.host_id, &members)
    });
    Ok(Json(OfferedElsewhere {
        hosts: mine.map(|h| h.host_id).take(HOSTS).collect(),
    }))
}

/// Turns monitoring of one thing off or on for several hosts: the switch
/// *Monitor* of a system service. It ignores the offer, or ends that.
#[utoipa::path(post, path = "/api/v2/devices/offers", tag = "devices", request_body = SeveralDecision,
    responses((status = 204, description = "Done for all of them"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn decide_on_several(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<SeveralDecision>,
) -> Result<StatusCode, ApiError> {
    // Always in the same order, so that two of these never wait for each other.
    let ids: Vec<i64> = BTreeSet::from_iter(body.hosts).into_iter().collect();
    if ids.is_empty() || ids.len() > HOSTS {
        return Err(field_error("hosts", "Choose 1 to 2,000 hosts."));
    }
    let reason = why(&body.reason)?;
    caller
        .require_on_hosts(&state.store, Permission::InventoryEdit, &ids)
        .await?;
    let (actor, origin) = (caller.actor(), caller.origin());
    let key = std::slice::from_ref(&body.offer);
    let (ignore, restore) = if body.ignore {
        (key, &[][..])
    } else {
        (&[][..], key)
    };
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    for id in ids {
        hosts::get(&mut tx, id, true)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
        let offers = saved::list(&mut tx, id).await.map_err(ApiError::internal)?;
        leave(&mut tx, (&actor, &origin), id, &offers, ignore, restore, reason).await?;
    }
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Adds checks of what a host reports, or ignores that it is new.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/offers", tag = "devices",
    params(("id" = i64, Path, description = "Host id")), request_body = OfferDecision,
    responses((status = 200, description = "The offers after that", body = DeviceOffers),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "A check with that name is there already", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn decide(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<OfferDecision>,
) -> Result<Json<DeviceOffers>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    if body.watch.len() + body.ignore.len() + body.restore.len() > MOST {
        return Err(field_error("watch", "At most 500 at once."));
    }
    let reason = why(&body.reason)?;
    let (actor, origin) = (caller.actor(), caller.origin());
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    hosts::get(&mut tx, id, true)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    let offers = saved::list(&mut tx, id).await.map_err(ApiError::internal)?;
    let adding = Services::new(state.store.clone(), state.settings.key_ring());
    for key in &body.watch {
        let Some(o) = find(&offers, key).filter(|o| o.gone_at.is_none()) else {
            return Err(field_error("watch", "The device does not have this any more."));
        };
        if o.service_id.is_some() {
            continue;
        }
        let there = services::for_host(&mut tx, id)
            .await
            .map_err(ApiError::internal)?;
        let taken = |s: &services::Service| s.name.to_lowercase() == o.name.to_lowercase();
        // Someone wants both: the same over SNMP and from the agent.
        let more = match o.kind.as_str() {
            _ if !there.iter().any(|s| s.kind != o.kind && taken(s)) => "",
            saved::AGENT => " (agent)",
            saved::MEDIA => " (media server)",
            saved::VIRT => " (hypervisor)",
            _ => " (SNMP)",
        };
        let short: String = o.name.chars().take(128 - more.len()).collect();
        let input = ServiceInput {
            name: format!("{short}{more}"),
            kind: ServiceKind::parse(&o.kind).unwrap_or(ServiceKind::Snmp),
            params: devices::health_params(&o.metric, &o.instance),
            secrets: Default::default(),
        };
        adding
            .create_in(&mut tx, id, &input, &actor, &origin)
            .await
            .map_err(service_error)?;
    }
    leave(
        &mut tx,
        (&actor, &origin),
        id,
        &offers,
        &body.ignore,
        &body.restore,
        reason,
    )
    .await?;
    let after = all(&mut tx, id).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(after))
}

/// The hosts whose devices have something new, or lost something that is
/// watched.
#[utoipa::path(get, path = "/api/v2/devices/changes", tag = "devices",
    responses((status = 200, body = Vec<ChangedDevice>)))]
pub async fn changed(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<ChangedDevice>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = saved::changed(&mut conn).await.map_err(ApiError::internal)?;
    let mine = all
        .into_iter()
        .filter(|c| caller.access.scope.sees_folder(c.folder_id));
    Ok(Json(
        mine.map(|c| ChangedDevice {
            host_id: c.host_id,
            host: c.host,
            new: c.new,
            gone: c.gone,
        })
        .collect(),
    ))
}
