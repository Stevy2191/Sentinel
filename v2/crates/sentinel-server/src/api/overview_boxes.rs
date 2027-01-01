//! `GET /api/v2/overview/boxes`: what the Hosts and Services boxes of the
//! Overview pages show, for the hosts the caller can see. Developer notes:
//! `v2/docs/dev/overview-pages.md`.

use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use sentinel_store::overview::Reach;
use sentinel_store::overview_boxes::{self as store, HostNow, ServiceNow, Step};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::{HostRef, folders};
use super::{ApiError, AppState};
use crate::near::{self, Near};

/// Names in one answer; the rest is a number.
const NAMED: usize = 50;
/// The same for what is close to a limit.
const CLOSEST: usize = 20;
const PARTS: [&str; 6] = ["counts", "names", "day", "week", "limits", "map"];

/// What to send.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct BoxesParams {
    /// Parts about hosts, with commas: `counts`, `names`, `day`, `week`,
    /// `limits`, `map`.
    pub hosts: String,
    /// The same about services.
    pub services: String,
    /// Only this folder or site and everything below it.
    pub folder_id: Option<i64>,
}

/// What was asked for.
#[derive(Debug, Serialize, ToSchema)]
pub struct BoxesView {
    /// About hosts.
    pub hosts: BoxParts,
    /// About services.
    pub services: BoxParts,
}

/// The parts that were asked for; the others are null.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct BoxParts {
    /// How many are in each state.
    pub counts: Option<Counts>,
    /// What is in trouble, the worst first.
    pub names: Option<Names>,
    /// How many were in trouble in each half hour of the last day.
    pub day: Option<Vec<Troubles>>,
    /// The same for each hour of the last 7 days.
    pub week: Option<Vec<Troubles>>,
    /// What is closest to the value where it warns, the closest first. For
    /// hosts, each is there once, with the closest of its services.
    pub limits: Option<Vec<Closest>>,
    /// Every single one, by site.
    pub map: Option<Vec<MapSite>>,
}

/// How many are in each state, as in `GET /overview`.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = BoxCounts)]
pub struct Counts {
    /// All of them.
    pub states: BTreeMap<String, i64>,
    /// By site, by name; the ones outside every site come last.
    pub sites: Vec<Group>,
    /// By kind, the most first.
    pub kinds: Vec<Group>,
}

/// Some of them.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = BoxGroup)]
pub struct Group {
    /// The site's folder; null for kinds, and outside every site.
    pub id: Option<i64>,
    /// Name of the site or the kind; null outside every site.
    pub name: Option<String>,
    /// How many are in each state.
    pub states: BTreeMap<String, i64>,
}

/// What is in trouble.
#[derive(Debug, Serialize, ToSchema)]
pub struct Names {
    /// The first 50.
    pub items: Vec<Named>,
    /// How many there are in all.
    pub total: usize,
}

/// A host or service in trouble.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = BoxNamed)]
pub struct Named {
    /// The host.
    pub host: HostRef,
    /// The service, when this is about one.
    pub service: Option<String>,
    /// That service's id.
    pub service_id: Option<i64>,
    /// How it is.
    pub state: String,
    /// What the check said.
    pub output: String,
    /// Since when (RFC 3339).
    pub since: Option<String>,
}

/// How many were in trouble at some time in a step.
#[derive(Debug, Serialize, ToSchema)]
pub struct Troubles {
    /// The step's start (RFC 3339).
    pub at: String,
    /// Down hosts, or critical services.
    pub critical: i64,
    /// Services with a warning.
    pub warning: i64,
    /// Unreachable hosts, or unknown services.
    pub unknown: i64,
}

/// A check and the value where it warns.
#[derive(Debug, Serialize, ToSchema)]
pub struct Closest {
    /// The host.
    pub host: HostRef,
    /// The service.
    pub service: String,
    /// Its id.
    pub service_id: i64,
    /// What was measured.
    pub metric: String,
    /// How much it is now.
    pub value: f64,
    /// Unit of both numbers.
    pub unit: String,
    /// Where it warns.
    pub limit: f64,
    /// It warns when the value is lower, not higher.
    pub below: bool,
    /// How far along it is, in percent: from 100 it warns (999 at most).
    pub percent: f64,
}

/// A site of the heat map.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = BoxMapSite)]
pub struct MapSite {
    /// Its folder; null outside every site.
    pub id: Option<i64>,
    /// Its name.
    pub name: Option<String>,
    /// Its hosts, by name.
    pub hosts: Vec<MapHost>,
}

/// A host of the heat map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapHost {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// A letter for the host, or one for each of its services: `0` to `9`
    /// is well, a higher number is closer to a limit; `c` critical or down,
    /// `w` warning, `u` unknown or unreachable, `p` in downtime, `n` not
    /// checked now.
    pub cells: String,
}

/// What a service is about, in the words of the Overview.
fn kind(s: &ServiceNow) -> &'static str {
    match (s.kind.as_str(), s.part.as_str()) {
        ("icmp" | "latency", _) => "Ping",
        ("tcp", _) => "Open ports",
        ("http", _) => "Websites",
        ("tls", _) => "Certificates",
        ("dns" | "domain", _) => "DNS and domains",
        ("push", _) => "Jobs",
        ("date", _) => "Dates",
        ("config", _) => "Config backups",
        ("media", _) => "Media",
        ("virt", _) => "Virtualization",
        ("snmp", "port") => "Ports and traffic",
        ("snmp" | "agent", "health") => measured(&s.metric),
        ("snmp" | "agent", _) => "Device answers",
        _ => "Other",
    }
}

/// The same for a value of a device or server, by its name.
fn measured(metric: &str) -> &'static str {
    const WORDS: [(&str, &[&str]); 7] = [
        ("Storage", &["storage", "disk", "raid"]),
        ("CPU and memory", &["cpu", "memory", "load_", "swap"]),
        (
            "Power and heat",
            &[
                "temperature",
                "fan",
                "power",
                "battery",
                "voltage",
                "ups_",
                "output_",
                "input_",
                "poe",
                "self_test",
                "sensor",
            ],
        ),
        // After "power_supply".
        ("Printer supplies", &["supply", "printer", "page_count"]),
        (
            "Services and programs",
            &[
                "service",
                "process",
                "script",
                "container",
                "listening",
                "sessions",
            ],
        ),
        (
            "Network",
            &[
                "network", "tunnel", "bgp", "ospf", "vrrp", "hsrp", "ha_", "sla", "link", "route", "qos",
                "dhcp", "stack",
            ],
        ),
        ("Hardware", &["hardware", "part_"]),
    ];
    WORDS
        .iter()
        .find(|(_, words)| words.iter().any(|w| metric.contains(w)))
        .map_or("Other", |(name, _)| *name)
}

/// How bad a state is; `None` when it is not trouble.
fn rank(state: &str) -> Option<usize> {
    ["down", "critical", "trouble", "warning", "unreachable", "unknown"]
        .iter()
        .position(|s| *s == state)
}

#[derive(Default)]
struct Sums<'a> {
    states: BTreeMap<String, i64>,
    // Outside every site comes last.
    sites: BTreeMap<(bool, String, Option<i64>), BTreeMap<String, i64>>,
    kinds: HashMap<&'a str, BTreeMap<String, i64>>,
}

impl<'a> Sums<'a> {
    fn add(&mut self, host: Option<&HostNow>, kind: &'a str, state: &str) {
        let site = host.map_or((true, String::new(), None), |h| {
            (h.site_id.is_none(), h.site.clone().unwrap_or_default(), h.site_id)
        });
        for sums in [
            &mut self.states,
            self.sites.entry(site).or_default(),
            self.kinds.entry(kind).or_default(),
        ] {
            *sums.entry(state.to_owned()).or_default() += 1;
        }
    }

    fn counts(self) -> Counts {
        let mut kinds: Vec<_> = self.kinds.into_iter().collect();
        kinds.sort_by_key(|(name, states)| (-states.values().sum::<i64>(), *name));
        Counts {
            states: self.states,
            sites: self
                .sites
                .into_iter()
                .map(|((_, name, id), states)| Group {
                    id,
                    name: id.map(|_| name),
                    states,
                })
                .collect(),
            kinds: kinds
                .into_iter()
                .map(|(name, states)| Group {
                    id: None,
                    name: Some(name.to_owned()),
                    states,
                })
                .collect(),
        }
    }
}

fn names(mut items: Vec<Named>) -> Names {
    let total = items.len();
    // Of the same kind, the newest first: that is the news.
    items.sort_by(|a, b| {
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| b.since.cmp(&a.since))
    });
    items.truncate(NAMED);
    Names { items, total }
}

/// The letter of the heat map.
fn cell(state: &str, near: Option<f64>) -> char {
    match state {
        "down" | "critical" => 'c',
        "warning" | "trouble" => 'w',
        "unreachable" | "unknown" => 'u',
        "downtime" | "affected" => 'p',
        "up" | "ok" => {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 9")]
            let step = (near.unwrap_or(0.0).clamp(0.0, 0.99) * 10.0) as u32;
            char::from_digit(step, 10).unwrap_or('0')
        }
        _ => 'n',
    }
}

/// The hosts by site, each with what `cells` says.
fn map(hosts: &[HostNow], cells: impl Fn(&HostNow) -> String) -> Vec<MapSite> {
    let mut sites: BTreeMap<(bool, &str, Option<i64>), Vec<MapHost>> = BTreeMap::new();
    for h in hosts {
        let cells = cells(h);
        if !cells.is_empty() {
            sites
                .entry((
                    h.site_id.is_none(),
                    h.site.as_deref().unwrap_or_default(),
                    h.site_id,
                ))
                .or_default()
                .push(MapHost {
                    id: h.host_id,
                    name: h.host.clone(),
                    cells,
                });
        }
    }
    sites
        .into_iter()
        .map(|((_, name, id), hosts)| MapSite {
            id,
            name: id.map(|_| name.to_owned()),
            hosts,
        })
        .collect()
}

fn closest<'a>(all: impl Iterator<Item = &'a Near>, hosts: &HashMap<i64, &HostNow>) -> Vec<Closest> {
    all.filter_map(|n| {
        let host = hosts.get(&n.host_id)?;
        Some(Closest {
            host: HostRef {
                id: n.host_id,
                name: host.host.clone(),
            },
            service: n.service.clone(),
            service_id: n.service_id,
            metric: n.metric.clone(),
            value: n.value,
            unit: n.unit.clone(),
            limit: n.limit,
            below: n.below,
            percent: (n.part * 1000.0).round().min(9990.0) / 10.0,
        })
    })
    .take(CLOSEST)
    .collect()
}

fn steps(all: Vec<Step>) -> Vec<Troubles> {
    all.into_iter()
        .map(|s| Troubles {
            at: s.at,
            critical: s.critical,
            warning: s.warning,
            unknown: s.unknown,
        })
        .collect()
}

fn asked(text: &str) -> Result<Vec<&str>, ApiError> {
    let parts: Vec<&str> = text.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.iter().all(|p| PARTS.contains(p)) {
        Ok(parts)
    } else {
        Err(ApiError::BadRequest(format!(
            "A part is one of {}.",
            PARTS.join(", ")
        )))
    }
}

/// What the boxes about hosts and services show.
#[utoipa::path(
    get, path = "/api/v2/overview/boxes", tag = "status",
    params(BoxesParams),
    responses(
        (status = 200, description = "The parts that were asked for", body = BoxesView),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<BoxesParams>, QueryRejection>,
) -> Result<Json<BoxesView>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let (of_hosts, of_services) = (asked(&p.hosts)?, asked(&p.services)?);
    let any = |all: &[&str], parts: &[&str]| parts.iter().any(|p| all.contains(p));
    let now = ["counts", "names", "limits", "map"];
    let mut view = BoxesView {
        hosts: BoxParts::default(),
        services: BoxParts::default(),
    };
    let scope = folders(&caller.access.scope);
    let reach = Reach {
        scope: scope.as_deref(),
        folder_id: p.folder_id,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;

    if any(&of_hosts, &now) || any(&of_services, &now) {
        let hosts = store::hosts(&mut conn, reach).await.map_err(ApiError::internal)?;
        let by_id: HashMap<i64, &HostNow> = hosts.iter().map(|h| (h.host_id, h)).collect();
        let services = if any(&of_services, &["counts", "names", "map"]) {
            store::services(&mut conn, reach)
                .await
                .map_err(ApiError::internal)?
        } else {
            Vec::new()
        };
        let near = if any(&of_hosts, &["limits", "map"]) || any(&of_services, &["limits", "map"]) {
            near::all(&mut conn).await.map_err(ApiError::internal)?
        } else {
            Vec::new()
        };

        if of_hosts.contains(&"counts") {
            let kinds = crate::tags::kinds(&mut conn).await.map_err(ApiError::internal)?;
            let kinds: HashMap<i64, &str> = kinds
                .hosts
                .iter()
                .copied()
                .zip(kinds.names.iter().map(String::as_str))
                .collect();
            let mut sums = Sums::default();
            for h in &hosts {
                let kind = kinds.get(&h.host_id).copied().unwrap_or("Device");
                sums.add(Some(h), kind, &h.state);
            }
            view.hosts.counts = Some(sums.counts());
        }
        if of_services.contains(&"counts") {
            let mut sums = Sums::default();
            for s in &services {
                sums.add(by_id.get(&s.host_id).copied(), kind(s), &s.state);
            }
            view.services.counts = Some(sums.counts());
        }
        if of_hosts.contains(&"names") {
            let bad = hosts.iter().filter(|h| rank(&h.state).is_some());
            view.hosts.names = Some(names(
                bad.map(|h| Named {
                    host: HostRef {
                        id: h.host_id,
                        name: h.host.clone(),
                    },
                    service: None,
                    service_id: None,
                    state: h.state.clone(),
                    output: h.output.clone(),
                    since: h.since.clone(),
                })
                .collect(),
            ));
        }
        if of_services.contains(&"names") {
            let bad = services.iter().filter(|s| rank(&s.state).is_some());
            view.services.names = Some(names(
                bad.filter_map(|s| {
                    Some(Named {
                        host: HostRef {
                            id: s.host_id,
                            name: by_id.get(&s.host_id)?.host.clone(),
                        },
                        service: Some(s.name.clone()),
                        service_id: Some(s.id),
                        state: s.state.clone(),
                        output: s.output.clone(),
                        since: s.since.clone(),
                    })
                })
                .collect(),
            ));
        }
        if of_services.contains(&"limits") {
            view.services.limits = Some(closest(near.iter(), &by_id));
        }
        if of_hosts.contains(&"limits") {
            let mut seen = std::collections::HashSet::new();
            let first = near.iter().filter(|n| seen.insert(n.host_id));
            view.hosts.limits = Some(closest(first, &by_id));
        }
        if of_hosts.contains(&"map") {
            // The closest comes first, so it is the one that stays.
            let mut parts: HashMap<i64, f64> = HashMap::new();
            for n in &near {
                parts.entry(n.host_id).or_insert(n.part);
            }
            view.hosts.map = Some(map(&hosts, |h| {
                cell(&h.state, parts.get(&h.host_id).copied()).to_string()
            }));
        }
        if of_services.contains(&"map") {
            let parts: HashMap<i64, f64> = near.iter().map(|n| (n.service_id, n.part)).collect();
            let mut cells: HashMap<i64, String> = HashMap::new();
            for s in &services {
                cells
                    .entry(s.host_id)
                    .or_default()
                    .push(cell(&s.state, parts.get(&s.id).copied()));
            }
            view.services.map = Some(map(&hosts, |h| {
                cells.get(&h.host_id).cloned().unwrap_or_default()
            }));
        }
    }

    for (services, asked) in [(false, &of_hosts), (true, &of_services)] {
        let into = if services {
            &mut view.services
        } else {
            &mut view.hosts
        };
        if asked.contains(&"day") {
            let all = store::history(&mut conn, reach, services, 30, 48).await;
            into.day = Some(steps(all.map_err(ApiError::internal)?));
        }
        if asked.contains(&"week") {
            let all = store::history(&mut conn, reach, services, 60, 168).await;
            into.week = Some(steps(all.map_err(ApiError::internal)?));
        }
    }
    Ok(Json(view))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_of_a_device_has_a_kind() {
        for (metric, name) in [
            ("cpu_pct", "CPU and memory"),
            ("storage_pct", "Storage"),
            ("supply_pct", "Printer supplies"),
            ("power_supply_state", "Power and heat"),
            ("services_trouble", "Services and programs"),
            ("bgp_neighbor_state", "Network"),
            ("something_else", "Other"),
        ] {
            assert_eq!(measured(metric), name, "{metric}");
        }
    }

    #[test]
    fn letters_of_the_heat_map() {
        assert_eq!(cell("up", None), '0');
        assert_eq!(cell("ok", Some(0.55)), '5');
        assert_eq!(cell("ok", Some(f64::INFINITY)), '9');
        assert_eq!(cell("down", Some(0.1)), 'c');
        assert_eq!(cell("affected", None), 'p');
        assert_eq!(cell("paused", None), 'n');
    }
}
