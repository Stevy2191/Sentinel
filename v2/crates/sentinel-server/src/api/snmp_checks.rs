//! `/api/v2/snmp-checks`: checks out of a MIB file (phase 3, G2). `look` asks
//! a device what it has of a MIB; `profile` makes a device profile out of
//! what someone chose. Trying and saving it is up to
//! `/api/v2/device-profiles`. All of it needs `settings.manage`. Developer
//! notes: `v2/docs/dev/mibs.md`.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use sentinel_mibs::{Entry, Kind, Mibs};
use sentinel_profiles::format::{Limits as Levels, Match, Oid as ProfileOid, Recommend, State as Means};
use sentinel_snmp::{Limits, Oid, SnmpError, Value};
use sentinel_store::{device_profiles, host_inventory, snmp_devices};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::devices::ProfileName;
use super::snmp_tool::{SnmpValue, reach, show};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::custom_checks::{self, Chosen};
use crate::devices::profiles;
use crate::mibs;

/// Looks at the same time.
static SLOTS: Semaphore = Semaphore::const_new(1);
/// How long one takes at most.
const LONGEST: Duration = Duration::from_secs(45);
/// Values taken from the device.
const MOST: usize = 20_000;
/// Examples of a column.
const EXAMPLES: usize = 5;
/// Why a password is no check: its value would be kept.
const PASSWORD: &str = "This may be a password, so Sentinel does not show it.";
/// Checks to make at once.
const CHOSEN: usize = 50;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/look", post(look))
        .route("/profile", post(profile))
}

/// What to look for, and where.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MibLook {
    /// The host. Its device has to have answered over SNMP before.
    pub host_id: i64,
    /// The MIB, such as `UPS-MIB`.
    pub module: String,
}

/// What a device has of a MIB.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibLookReply {
    /// The device answered to the end.
    pub ok: bool,
    /// How it went.
    pub message: String,
    /// The profile that the device has now.
    pub profile: Option<ProfileName>,
    /// Values that the MIB has.
    pub asked: usize,
    /// What answered, the useful ones first.
    pub values: Vec<MibAnswer>,
    /// Some tables were too long to be read to the end.
    pub more: bool,
}

/// A value that a device has.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibAnswer {
    /// What to read: a single value (it ends in 0), or a column.
    pub oid: String,
    /// Its name in the MIB.
    pub symbol: String,
    /// What the MIB says about it.
    pub description: String,
    /// A column of a table: there will be a check for each row.
    pub table: bool,
    /// How many rows it has.
    pub rows: usize,
    /// How it is now (5 at most).
    pub now: Vec<SnmpValue>,
    /// Worth watching for most people: choose it from the start.
    pub useful: bool,
    /// Why it cannot be a check.
    pub not_a_check: Option<String>,
    /// How a check of it could look. Give it back as it is, or changed.
    pub check: CustomCheck,
}

/// A check made out of a MIB.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomCheck {
    /// What to read.
    pub oid: String,
    /// Its name in the MIB.
    pub symbol: String,
    /// Its name for people. For a column, `{label}` stands for which row; it
    /// is put at the end when it is not there.
    pub name: String,
    /// Its unit.
    #[serde(default)]
    pub unit: String,
    /// Multiplied with the value, such as 0.1.
    #[serde(default)]
    pub scale: Option<f64>,
    /// For a column: the one with the names of its rows. Without it they are
    /// numbered.
    #[serde(default)]
    pub label: Option<String>,
    /// What its numbers mean.
    #[serde(default)]
    pub states: Vec<CustomState>,
    /// It should stay as it is at the first look; anything else is a
    /// warning. For words and texts.
    #[serde(default)]
    pub usual: bool,
    /// `{"high": {"warning": 80, "critical": 90}, "low": null, "for_minutes": 5}`
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub thresholds: Option<Levels>,
    /// `watch`: every device with the profile is offered it as something new;
    /// `graph`: a graph without a check; `offer`: for who wants it.
    #[schema(value_type = String)]
    #[serde(default)]
    pub recommend: Recommend,
}

/// What a number means.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomState {
    /// The number.
    pub value: i64,
    /// The word.
    pub word: String,
    /// `ok`, `warning`, `critical`, `unknown`, or `skip`: nothing is there,
    /// so there is no check. Empty when Sentinel cannot tell; then someone
    /// has to say, or it is unknown.
    #[schema(value_type = Option<String>)]
    #[serde(default)]
    pub state: Option<Means>,
}

/// Checks to make a profile of.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomProfile {
    /// The host that was looked at. All devices like it get the checks.
    pub host_id: i64,
    /// The checks (50 at most).
    pub checks: Vec<CustomCheck>,
    /// What a new profile is called. Left out: the model of the device.
    #[serde(default)]
    pub name: Option<String>,
}

/// A profile that is not saved yet.
#[derive(Debug, Serialize, ToSchema)]
pub struct CustomProfileReply {
    /// Its id, for `PUT /api/v2/device-profiles/{id}`.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The device has one of people's own already: the checks are put into it.
    pub adds_to: bool,
    /// The file. `POST /api/v2/device-profiles/preview` says which hosts would
    /// get it, `/test` tries it on one.
    pub source: String,
}

/// Something of the MIB that a device may have.
struct Wanted {
    entry: Entry,
    /// Its number.
    oid: Vec<u32>,
    rows: usize,
    now: Vec<(Vec<u32>, Value)>,
}

fn arcs(oid: &str) -> Vec<u32> {
    oid.split('.').filter_map(|a| a.parse().ok()).collect()
}

/// Asks for all single values, then table by table. What was read before an
/// error stays.
async fn ask(
    device: &mut sentinel_snmp::Device,
    library: &Mibs,
    wanted: &mut [Wanted],
) -> (bool, Result<(), SnmpError>) {
    let single: Vec<Oid> = wanted
        .iter()
        .filter(|w| w.entry.kind == Kind::Value)
        .map(|w| Oid::from_slice(&[w.oid.as_slice(), &[0]].concat()))
        .collect();
    let mut got: Vec<(Oid, Value)> = Vec::new();
    if !single.is_empty() {
        match device.get(&single).await {
            Ok(v) => got.extend(v),
            Err(e) => return (false, Err(e)),
        }
    }
    let mut tables: Vec<Vec<u32>> = wanted
        .iter()
        .filter(|w| w.entry.kind == Kind::Column)
        // A column is two levels below its table.
        .filter_map(|w| w.oid.get(..w.oid.len().checked_sub(2)?).map(<[u32]>::to_vec))
        .collect();
    tables.sort();
    tables.dedup();
    let (mut more, mut done) = (false, Ok(()));
    for t in tables {
        match device.walk(&Oid::from_slice(&t)).await {
            Ok(w) => {
                more |= !w.complete;
                got.extend(w.values);
            }
            Err(e) => {
                done = Err(e);
                break;
            }
        }
    }
    let place: BTreeMap<Vec<u32>, usize> = wanted
        .iter()
        .enumerate()
        .map(|(i, w)| (w.oid.clone(), i))
        .collect();
    for (oid, value) in got {
        let row = library.name(oid.arcs()).row.len();
        let at = oid
            .arcs()
            .len()
            .checked_sub(row)
            .and_then(|n| oid.arcs().get(..n));
        let found = at.and_then(|a| place.get(a)).and_then(|i| wanted.get_mut(*i));
        if let Some(w) = found {
            w.rows += 1;
            if w.now.len() < EXAMPLES {
                w.now.push((oid.arcs().to_vec(), value));
            }
        }
    }
    (more, done)
}

/// Host and device, for who may see the host.
async fn device_of(
    state: &AppState,
    caller: &Caller,
    host: i64,
) -> Result<snmp_devices::SnmpDevice, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, host, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    snmp_devices::get(&mut conn, host)
        .await
        .map_err(ApiError::internal)?
        .filter(|d| d.looked_at.is_some())
        .ok_or_else(|| {
            ApiError::Conflict("The device of this host has not answered over SNMP yet.".to_owned())
        })
}

/// Asks a host's device for everything that a MIB names, and says how checks
/// of what it has could look. Nothing is kept.
#[utoipa::path(post, path = "/api/v2/snmp-checks/look", tag = "mibs", request_body = MibLook,
    responses((status = 200, body = MibLookReply), (status = 403, body = super::ErrorBody),
              (status = 404, description = "No such host or MIB", body = super::ErrorBody),
              (status = 409, description = "The device never answered over SNMP", body = super::ErrorBody),
              (status = 503, description = "Someone else is looking", body = super::ErrorBody)))]
pub async fn look(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<MibLook>,
) -> Result<Json<MibLookReply>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let known = device_of(&state, &caller, body.host_id).await?;
    let library = mibs::current(&state.store).await.map_err(super::mibs::failed)?;
    let (values, _) = library.of_module(&body.module);
    if values.is_empty() {
        return Err(ApiError::NotFound(
            "There is no such MIB, or it has nothing to ask for.".to_owned(),
        ));
    }
    let _slot = SLOTS.try_acquire().map_err(|_| {
        ApiError::Unavailable("Someone else is looking right now. Try again in a minute.".to_owned())
    })?;
    let names: Vec<&str> = values.iter().map(|v| v.name.as_str()).collect();
    let skip = custom_checks::common(&names);
    let asked = values.len();
    let mut wanted: Vec<Wanted> = values
        .into_iter()
        .map(|entry| Wanted {
            oid: arcs(&entry.oid),
            entry,
            rows: 0,
            now: Vec::new(),
        })
        .collect();
    let limits = Limits {
        deadline: LONGEST,
        values: MOST,
        ..Limits::default()
    };
    let event = ("snmp_checks.look", json!({ "module": body.module }));
    let (host, more, done) = match reach(&state, &caller, body.host_id, event, limits).await? {
        Ok(mut r) => {
            let (more, done) = ask(&mut r.device, &library, &mut wanted).await;
            (r.host, more, done)
        }
        Err(e) => (String::new(), false, Err(e)),
    };
    wanted.retain(|w| w.rows > 0);
    let mut out: Vec<MibAnswer> = wanted
        .iter()
        .map(|w| answer(&library, w, &wanted, skip))
        .collect();
    // In the order of the MIB otherwise.
    out.sort_by_key(|a| (!a.useful, a.not_a_check.is_some()));
    Ok(Json(MibLookReply {
        ok: done.is_ok(),
        message: match &done {
            Err(e) => e.to_string(),
            Ok(()) if out.is_empty() => format!("{host} has nothing of {}.", body.module),
            Ok(()) => format!("{host} has {} of the {asked} values.", out.len()),
        },
        profile: known.profile.map(ProfileName::of),
        asked,
        values: out,
        more,
    }))
}

fn answer(library: &Mibs, w: &Wanted, all: &[Wanted], skip: usize) -> MibAnswer {
    let e = &w.entry;
    let s = custom_checks::suggest(e, skip);
    let table = e.kind == Kind::Column;
    let oid = if table {
        e.oid.clone()
    } else {
        format!("{}.0", e.oid)
    };
    // The best column of the same table to tell its rows apart.
    let same_row = |o: &Wanted| {
        o.oid.len() == w.oid.len() && o.oid.split_last().map(|x| x.1) == w.oid.split_last().map(|x| x.1)
    };
    let label = all
        .iter()
        .filter(|o| table && same_row(o) && o.oid != w.oid && !mibs::secret(library, &o.oid))
        .map(|o| (custom_checks::names_rows(&o.entry), o))
        .filter(|(fits, o)| *fits > 0 && o.now.iter().any(|(_, v)| v.text().is_some_and(|t| !t.is_empty())))
        .max_by_key(|(fits, _)| *fits)
        .map(|(_, o)| o.entry.oid.clone());
    let text = w.now.iter().all(|(_, v)| v.number().is_none());
    MibAnswer {
        oid: oid.clone(),
        symbol: e.name.clone(),
        description: e.description.clone(),
        table,
        rows: w.rows,
        now: w.now.iter().map(|(o, v)| show(library, o, v)).collect(),
        useful: s.useful && !text,
        not_a_check: if mibs::secret(library, &w.oid) {
            Some(PASSWORD.to_owned())
        } else {
            s.counts
                .then(|| "It only counts up, so there is no value to compare.".to_owned())
        },
        check: CustomCheck {
            oid,
            symbol: e.name.clone(),
            name: if table {
                format!("{} {{label}}", s.title)
            } else {
                s.title
            },
            unit: if text { String::new() } else { s.unit },
            scale: s.scale.filter(|_| !text),
            label,
            states: s
                .states
                .into_iter()
                .map(|(value, word, state)| CustomState { value, word, state })
                .collect(),
            usual: text,
            thresholds: None,
            recommend: if s.useful && !text {
                Recommend::Watch
            } else {
                Recommend::Offer
            },
        },
    }
}

fn chosen(library: &Mibs, c: CustomCheck) -> Result<Chosen, String> {
    let oid: ProfileOid = c.oid.parse()?;
    let label = c.label.filter(|l| !l.is_empty()).map(|l| l.parse()).transpose()?;
    if library
        .entry_of(&oid.0)
        .is_some_and(|e| e.base.starts_with("Counter"))
    {
        return Err("It only counts up, so there is no value to compare.".to_owned());
    }
    if [Some(&oid), label.as_ref()]
        .into_iter()
        .flatten()
        .any(|o| mibs::secret(library, &o.0))
    {
        return Err(PASSWORD.to_owned());
    }
    if c.name.trim().is_empty() {
        return Err("Give it a name.".to_owned());
    }
    Ok(Chosen {
        oid,
        symbol: c.symbol,
        name: c.name.trim().to_owned(),
        unit: c.unit.trim().to_owned(),
        scale: c.scale,
        label,
        states: c
            .states
            .into_iter()
            .map(|s| (s.value, s.word, s.state.unwrap_or(Means::Unknown)))
            .collect(),
        usual: c.usual,
        limits: c.thresholds,
        recommend: c.recommend,
    })
}

/// Makes a device profile out of chosen checks: a new one for devices like
/// this host's, or the one of people's own that it has already with the
/// checks added. Nothing is saved.
#[utoipa::path(post, path = "/api/v2/snmp-checks/profile", tag = "mibs", request_body = CustomProfile,
    responses((status = 200, body = CustomProfileReply), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "The profile it has cannot be added to", body = super::ErrorBody),
              (status = 422, description = "`fields.checks` says what is wrong with one", body = super::ErrorBody)))]
pub async fn profile(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<CustomProfile>,
) -> Result<Json<CustomProfileReply>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let known = device_of(&state, &caller, body.host_id).await?;
    if body.checks.is_empty() || body.checks.len() > CHOSEN {
        return Err(field_error("checks", &format!("Choose 1 to {CHOSEN} checks.")));
    }
    let library = mibs::current(&state.store).await.map_err(super::mibs::failed)?;
    let mut checks = Vec::new();
    for c in body.checks {
        let name = c.name.clone();
        checks.push(chosen(&library, c).map_err(|e| field_error("checks", &format!("{name}: {e}")))?);
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let own = device_profiles::list(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    let parts = host_inventory::list(&mut conn, body.host_id)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let (all, _) = profiles::with(&own);
    let has = known.profile.as_deref().unwrap_or_default();
    let under = all
        .get(has)
        .or_else(|| all.get(sentinel_profiles::library::GENERIC))
        .ok_or_else(|| ApiError::Conflict("The device has no profile yet.".to_owned()))?;
    let reply = if let Some(mine) = own.iter().find(|o| o.id == under.id) {
        CustomProfileReply {
            id: mine.id.clone(),
            name: under.name.clone(),
            adds_to: true,
            source: custom_checks::add_to(&mine.source, under, &checks).ok_or_else(|| {
                ApiError::Conflict(format!(
                    "Checks cannot be added to {} by themselves. Change its file on the Device profiles page.",
                    under.name
                ))
            })?,
        }
    } else {
        let object: Option<ProfileOid> = known.object_id.as_deref().and_then(|o| o.parse().ok());
        let text = known.description.unwrap_or_default();
        // Many devices may share a number. What told this one from the
        // others does so here too.
        let by = all
            .pick(object.as_ref(), &text, &[])
            .filter(|p| p.profile.id == under.id)
            .and_then(|p| p.by.cloned());
        let fits =
            Match {
                agent: None,
                media: None,
                virt: None,
                object_id: Some(object.ok_or_else(|| {
                    ApiError::Conflict("The device does not say what model it is.".to_owned())
                })?),
                description: by.and_then(|m| m.description),
                answers: None,
            };
        let model = parts
            .into_iter()
            .find(|p| p.item == host_inventory::ITSELF)
            .and_then(|p| p.facts.get("model").cloned());
        let name = body
            .name
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
            .or(model)
            .unwrap_or_else(|| format!("{} (own checks)", under.name));
        let id = custom_checks::free_id(&name, |i| all.get(i).is_some() || own.iter().any(|o| o.id == i));
        CustomProfileReply {
            source: custom_checks::new_profile(&id, &name, under, &fits, &checks),
            id,
            name,
            adds_to: false,
        }
    };
    // It has to work before anyone sees it.
    super::device_profiles::tried(&own, &reply.source, false).map_err(|e| match e {
        ApiError::Validation(f) => field_error("checks", f.get("source").map_or("", String::as_str)),
        e => e,
    })?;
    Ok(Json(reply))
}
