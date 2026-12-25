//! `GET /api/v2/hosts/{id}/connected` (phase 4, B3): what is connected to a
//! device. Developer notes: `v2/docs/dev/connections.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::{connected as store, interfaces};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::ports::PortRef;
use super::status::HostRef;
use super::{ApiError, AppState};
use crate::connections::maker;
use crate::connections::place::{self, How, Port, Sighting};

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/connected", get(connected))
}

/// An address of a station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct StationAddress {
    /// The address, from the ARP table of a router.
    pub address: String,
    /// Its name in DNS.
    pub dns: Option<String>,
    /// What it calls itself over NetBIOS.
    pub netbios: Option<String>,
}

/// Something that is connected.
#[derive(Debug, Serialize, ToSchema)]
pub struct Station {
    /// MAC address.
    pub mac: String,
    /// Who made it, by its MAC address; null for one that is made up, as
    /// phones do on Wi-Fi.
    pub maker: Option<String>,
    /// The device made its MAC address up.
    pub made_up: bool,
    /// The host in Sentinel that it is, when the caller may see it.
    pub host: Option<HostRef>,
    /// More hosts in Sentinel with its address, those the caller may see.
    pub also: Vec<HostRef>,
    /// It is a host in Sentinel, also when the caller may not see which.
    pub in_sentinel: bool,
    /// What it calls itself over LLDP or CDP.
    pub says: Option<String>,
    /// Its addresses.
    pub addresses: Vec<StationAddress>,
    /// The port of this device; null when it does not say.
    pub port: Option<PortRef>,
    /// VLAN, when the device says it.
    pub vlan: Option<i32>,
    /// `port`: on this port. `access_point`: through the access point on it.
    /// `switch`: somewhere behind the switch on it, which Sentinel cannot
    /// read. `arp`: only the ARP table has it, no switch does.
    pub how: String,
    /// The access point or the switch on that port, as it calls itself.
    pub via: Option<String>,
    /// Since when it is there (Unix seconds).
    pub since: i64,
    /// When it was seen there last (Unix seconds).
    pub seen: i64,
}

/// What is connected to a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct Connected {
    /// By port. What is closer to another switch is on that one's list.
    pub stations: Vec<Station>,
}

/// What each of these ports leads to.
pub(super) async fn ports(
    conn: &mut PgConnection,
    ids: &[i64],
    at: i64,
    sees: &(dyn Fn(i64) -> bool + Sync),
) -> Result<HashMap<i64, Port>, sentinel_store::StoreError> {
    let mut out: HashMap<i64, Port> = HashMap::new();
    for (id, n) in store::stations_on(conn, ids, at).await? {
        out.entry(id).or_default().stations = n;
    }
    let mut others: HashMap<i64, BTreeSet<String>> = HashMap::new();
    for s in store::said_of(conn, ids).await? {
        let p = out.entry(s.port_id).or_default();
        match s.kind.as_str() {
            "switch" | "router" => p.switch = true,
            "access_point" => p.access_point = true,
            _ => p.end = true,
        }
        if s.kind != "phone" {
            others
                .entry(s.port_id)
                .or_default()
                .insert(s.host_id.map_or_else(|| s.name.clone(), |h| h.to_string()));
        }
        p.host_id = p.host_id.or(s.host_id);
        let host = s.host.filter(|_| s.folder_id.is_some_and(sees));
        let name = host.or(Some(s.name).filter(|n| !n.is_empty()));
        p.name = p.name.take().or(name);
    }
    for (id, names) in others {
        // Two that both speak: something that does not is in between.
        if names.len() > 1
            && let Some(p) = out.get_mut(&id)
        {
            *p = Port {
                switch: true,
                stations: p.stations,
                ..Port::default()
            };
        }
    }
    Ok(out)
}

/// What is connected to a device, from its MAC table and those of all other
/// switches, or from its ARP table.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/connected", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Connected), (status = 404, body = super::ErrorBody)))]
pub async fn connected(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Connected>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::ports::seen(&mut conn, &caller, id).await?;
    let scope = &caller.access.scope;
    let stations = stations(&mut conn, id, crate::triggers::now(), &|f| scope.sees_folder(f))
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Connected { stations }))
}

/// One station before its names are known.
struct Found {
    port: Option<i64>,
    vlan: Option<i32>,
    how: &'static str,
    via: Option<String>,
    since: i64,
    seen: i64,
}

/// What is connected to a device, by port. `sees`: the caller may see hosts in
/// this folder.
pub async fn stations(
    conn: &mut PgConnection,
    host: i64,
    at: i64,
    sees: &(dyn Fn(i64) -> bool + Sync),
) -> Result<Vec<Station>, sentinel_store::StoreError> {
    let seen = store::sightings(conn, host, at).await?;
    let only = store::only_in_arp(conn, host, at).await?;
    let macs: BTreeSet<String> = seen
        .iter()
        .map(|s| s.mac.clone())
        .chain(only.iter().map(|o| o.mac.clone()))
        .collect();
    let macs: Vec<String> = macs.into_iter().collect();
    let mut owners: HashMap<String, Vec<store::Owner>> = HashMap::new();
    for o in store::owners(conn, &macs, at).await? {
        owners.entry(o.mac.clone()).or_default().push(o);
    }
    let ids: BTreeSet<i64> = seen.iter().map(|s| s.port_id).collect();
    let ports = ports(conn, &ids.into_iter().collect::<Vec<_>>(), at, sees).await?;
    let all: Vec<Sighting> = seen
        .into_iter()
        .map(|s| Sighting {
            // Of several, the one that is known to be on the port.
            owner: owners.get(&s.mac).and_then(|all| {
                let on = ports.get(&s.port_id).and_then(|p| p.host_id);
                let said = all.iter().find(|o| Some(o.host_id) == on);
                said.or(all.first()).map(|o| o.host_id)
            }),
            mac: s.mac,
            host_id: s.host_id,
            port_id: s.port_id,
            vlan: s.vlan,
            since: s.since,
            seen: s.seen,
        })
        .collect();
    let mut found: BTreeMap<String, Found> = place::place(&all, &ports)
        .into_iter()
        .filter(|(_, (s, _))| s.host_id == host)
        .map(|(mac, (s, how))| {
            let via = ports.get(&s.port_id).and_then(|p| p.name.clone());
            let f = Found {
                port: Some(s.port_id),
                vlan: Some(s.vlan).filter(|v| *v > 0),
                how: how.as_str(),
                via: via.filter(|_| how != How::Port),
                since: s.since,
                seen: s.seen,
            };
            (mac, f)
        })
        .collect();
    for o in only {
        found.insert(
            o.mac,
            Found {
                port: o.port_id,
                vlan: None,
                how: "arp",
                via: None,
                since: o.since,
                seen: o.seen,
            },
        );
    }
    let shown: Vec<String> = found.keys().cloned().collect();
    let mut addresses: HashMap<String, Vec<StationAddress>> = HashMap::new();
    for a in store::addresses(conn, &shown, at).await? {
        addresses.entry(a.mac).or_default().push(StationAddress {
            address: a.address,
            dns: a.dns,
            netbios: a.netbios,
        });
    }
    let said: HashMap<String, String> = store::said_at(conn, &shown)
        .await?
        .into_iter()
        .map(|s| (s.address, s.name))
        .collect();
    let own = interfaces::list(conn, host).await?;
    let order: HashMap<i64, (usize, &str)> = own
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id, (i, p.seen.name.as_str())))
        .collect();
    let mut out: Vec<(usize, Station)> = found
        .into_iter()
        .map(|(mac, mut f)| {
            let owner = owners.get(&mac);
            let mut hosts = owner
                .into_iter()
                .flatten()
                .filter(|o| sees(o.folder_id))
                .map(|o| HostRef {
                    id: o.host_id,
                    name: o.name.clone(),
                });
            let addresses = addresses.remove(&mac).unwrap_or_default();
            let says = addresses.iter().find_map(|a| said.get(&a.address)).cloned();
            // The access point or the switch on the port is not behind itself.
            if says.is_some() && says == f.via {
                f.how = How::Port.as_str();
                f.via = None;
            }
            let port = f.port.and_then(|p| Some((p, order.get(&p)?)));
            let station = Station {
                maker: maker::maker(&mac).map(str::to_owned),
                made_up: maker::is_made_up(&mac),
                host: hosts.next(),
                also: hosts.collect(),
                in_sentinel: owner.is_some(),
                says,
                addresses,
                port: port.map(|(id, (_, name))| PortRef {
                    id,
                    name: (*name).to_owned(),
                }),
                vlan: f.vlan,
                how: f.how.to_owned(),
                via: f.via,
                since: f.since,
                seen: f.seen,
                mac,
            };
            (port.map_or(usize::MAX, |(_, (i, _))| *i), station)
        })
        .collect();
    out.sort_by(|a, b| (a.0, &a.1.mac).cmp(&(b.0, &b.1.mac)));
    Ok(out.into_iter().map(|(_, s)| s).collect())
}
