//! Scans of address ranges, and what they look for (phase 4, E1 and E2).
//! A scan sends packets and credentials to places that people name, so it
//! needs the right to change hosts everywhere, and nobody limited to some
//! sites has it. Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use jiff::civil::Time;
use sentinel_store::audit::{self, AuditEvent, Change, ChangeAction, Outcome};
use sentinel_store::discovery::{self as store, Policy, Run, Scan, ScanFields};
use sentinel_store::{StoreError, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::credentials::{self, At, Named, Use};
use crate::discovery::policy::{self, LOOKS, Look};
use crate::discovery::ranges::{Ranges, Wrong};
use crate::discovery::{self, ScanError};
use crate::triggers::now;

/// Most scans, policies, and lines of ranges in one scan.
const MAX_SCANS: usize = 200;
const MAX_POLICIES: usize = 50;
const MAX_LINES: usize = 256;
/// Most credentials that a scan tries on each device.
const MAX_CREDENTIALS: usize = 10;
/// Runs shown of one scan.
const RUNS: i64 = 30;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/discovery/policies", get(policies).post(create_policy))
        .route(
            "/discovery/policies/{id}",
            put(update_policy).delete(remove_policy),
        )
        .route("/discovery/scans", get(scans).post(create_scan))
        .route("/discovery/scans/{id}", put(update_scan).delete(remove_scan))
        .route("/discovery/scans/{id}/run", post(run_scan))
        .route("/discovery/scans/{id}/stop", post(stop_scan))
        .route("/discovery/scans/{id}/runs", get(scan_runs))
}

pub(super) fn need(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::InventoryEdit)
}

/// The text of a name, or what is wrong with it.
pub(super) fn name(text: &str, max: usize) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Give it a name.".to_owned());
    }
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(format!("At most {max} characters, on one line."));
    }
    Ok(text.to_owned())
}

pub(super) async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    (object_type, id): (&'static str, i64),
    action: ChangeAction,
    (before, after): (Option<Value>, Option<Value>),
) -> Result<(), ApiError> {
    let change = Change {
        object_type,
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Detection policies

/// What to look for on each address, and what of that to watch.
#[derive(Debug, Serialize, ToSchema)]
pub struct PolicyView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Keys of what is looked for.
    pub look_for: Vec<String>,
    /// Those that get a check when a device is added.
    pub watch: Vec<String>,
    /// How many scans use it.
    pub scans: i64,
}

impl From<Policy> for PolicyView {
    fn from(p: Policy) -> Self {
        Self {
            id: p.id,
            name: p.name,
            look_for: p.look_for,
            watch: p.watch,
            scans: p.scans,
        }
    }
}

/// All policies, and what one can hold.
#[derive(Debug, Serialize, ToSchema)]
pub struct PoliciesReply {
    /// By name.
    pub policies: Vec<PolicyView>,
    /// Everything that can be looked for.
    pub looks: Vec<Look>,
}

/// What to write down about a policy.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyRequest {
    /// 1 to 64 characters, one of a kind.
    pub name: String,
    /// Keys of what to look for; at least one.
    pub look_for: Vec<String>,
    /// Those of them that get a check.
    pub watch: Vec<String>,
}

fn policy_logged(p: &Policy) -> Value {
    json!({ "name": p.name, "look_for": p.look_for, "watch": p.watch })
}

/// Keys in the order that everything is shown in, each once.
fn keys(field: &str, given: &[String], wrong: &mut BTreeMap<String, String>) -> Vec<String> {
    if let Some(k) = given.iter().find(|k| policy::find(k).is_none()) {
        wrong.insert(field.to_owned(), format!("Sentinel cannot look for {k}."));
    }
    LOOKS
        .iter()
        .filter(|l| given.iter().any(|g| g == l.key))
        .map(|l| l.key.to_owned())
        .collect()
}

/// Name, what to look for, and what to watch.
fn policy_fields(body: &PolicyRequest) -> Result<(String, Vec<String>, Vec<String>), ApiError> {
    let mut wrong = BTreeMap::new();
    let name = name(&body.name, 64).unwrap_or_else(|why| {
        wrong.insert("name".to_owned(), why);
        String::new()
    });
    let look_for = keys("look_for", &body.look_for, &mut wrong);
    let watch = keys("watch", &body.watch, &mut wrong);
    let not = |field: &str, wrong: &BTreeMap<String, String>| !wrong.contains_key(field);
    if look_for.is_empty() && not("look_for", &wrong) {
        wrong.insert("look_for".to_owned(), "Choose at least one.".to_owned());
    }
    if watch.iter().any(|w| !look_for.contains(w)) && not("watch", &wrong) {
        wrong.insert(
            "watch".to_owned(),
            "Only what is looked for can be watched.".to_owned(),
        );
    }
    if wrong.is_empty() {
        Ok((name, look_for, watch))
    } else {
        Err(ApiError::Validation(wrong))
    }
}

fn policy_not_found() -> ApiError {
    ApiError::NotFound("The detection policy was not found.".to_owned())
}

fn policy_taken(e: StoreError) -> ApiError {
    if e.unique_violation() == Some(store::POLICY_TAKEN) {
        super::auth::field_error("name", "There is a policy with that name already.")
    } else {
        ApiError::internal(e)
    }
}

async fn policy_of(conn: &mut PgConnection, id: i64) -> Result<Policy, ApiError> {
    let all = store::policies(conn).await.map_err(ApiError::internal)?;
    all.into_iter().find(|p| p.id == id).ok_or_else(policy_not_found)
}

/// The detection policies, and everything that one can look for.
#[utoipa::path(get, path = "/api/v2/discovery/policies", tag = "discovery",
    responses((status = 200, body = PoliciesReply), (status = 403, body = super::ErrorBody)))]
pub async fn policies(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<PoliciesReply>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::policies(&mut conn).await.map_err(ApiError::internal)?;
    Ok(Json(PoliciesReply {
        policies: all.into_iter().map(PolicyView::from).collect(),
        looks: LOOKS.to_vec(),
    }))
}

/// Adds a detection policy.
#[utoipa::path(post, path = "/api/v2/discovery/policies", tag = "discovery", request_body = PolicyRequest,
    responses((status = 201, body = PolicyView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_policy(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<PolicyRequest>,
) -> Result<(StatusCode, Json<PolicyView>), ApiError> {
    need(&caller)?;
    let (name, look_for, watch) = policy_fields(&body)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    if store::policies(&mut tx).await.map_err(ApiError::internal)?.len() >= MAX_POLICIES {
        return Err(ApiError::Conflict(format!(
            "There are at most {MAX_POLICIES} policies."
        )));
    }
    let id = store::save_policy(&mut tx, None, &name, &look_for, &watch)
        .await
        .map_err(policy_taken)?
        .ok_or_else(policy_not_found)?;
    let p = policy_of(&mut tx, id).await?;
    let change = (None, Some(policy_logged(&p)));
    record(
        &mut tx,
        &caller,
        ("detection_policy", id),
        ChangeAction::Create,
        change,
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(p.into())))
}

/// Changes a detection policy. Scans use it from their next run on.
#[utoipa::path(put, path = "/api/v2/discovery/policies/{id}", tag = "discovery", request_body = PolicyRequest,
    params(("id" = i64, Path, description = "Policy id")),
    responses((status = 200, body = PolicyView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update_policy(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<PolicyRequest>,
) -> Result<Json<PolicyView>, ApiError> {
    need(&caller)?;
    let (name, look_for, watch) = policy_fields(&body)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = policy_of(&mut tx, id).await?;
    store::save_policy(&mut tx, Some(id), &name, &look_for, &watch)
        .await
        .map_err(policy_taken)?
        .ok_or_else(policy_not_found)?;
    let p = policy_of(&mut tx, id).await?;
    let change = (Some(policy_logged(&was)), Some(policy_logged(&p)));
    record(
        &mut tx,
        &caller,
        ("detection_policy", id),
        ChangeAction::Update,
        change,
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(p.into()))
}

/// Deletes a detection policy that no scan uses.
#[utoipa::path(delete, path = "/api/v2/discovery/policies/{id}", tag = "discovery",
    params(("id" = i64, Path, description = "Policy id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "A scan uses it", body = super::ErrorBody)))]
pub async fn remove_policy(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = policy_of(&mut tx, id).await?;
    if !store::delete_policy(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict(
            "A scan uses this policy. Choose another one there first.".to_owned(),
        ));
    }
    let change = (Some(policy_logged(&was)), None);
    record(
        &mut tx,
        &caller,
        ("detection_policy", id),
        ChangeAction::Delete,
        change,
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Scans

/// A run of a scan.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunView {
    /// Id.
    pub id: i64,
    /// `waiting`, `running`, `done`, `stopped` or `failed`.
    pub state: String,
    /// Addresses in all.
    pub total: i32,
    /// How many of them are done.
    pub done: i32,
    /// Something new answered at so many.
    pub answered: i32,
    /// So many are hosts already.
    pub known: i32,
    /// So many devices were not known before.
    pub found: i32,
    /// Who started it; empty for its schedule.
    pub asked_by: String,
    /// When it was asked for (Unix seconds).
    pub queued_at: i64,
    /// When it began.
    pub started_at: Option<i64>,
    /// When it ended.
    pub ended_at: Option<i64>,
    /// Why it failed.
    pub error: Option<String>,
}

impl From<Run> for RunView {
    fn from(r: Run) -> Self {
        Self {
            id: r.id,
            state: r.state,
            total: r.total,
            done: r.position,
            answered: r.answered,
            known: r.known,
            found: r.found,
            asked_by: r.asked_by,
            queued_at: r.queued_at,
            started_at: r.started_at,
            ended_at: r.ended_at,
            error: r.error,
        }
    }
}

/// A credential that a scan tries.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScanCredential {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `snmp_v1`, `snmp_v2c` or `snmp_v3`. The first two are sent in the
    /// clear.
    pub kind: String,
}

/// A scan.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScanView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `every`: each address of the ranges; `neighbors`: those that devices
    /// know over LLDP, CDP and ARP, from one to the next, within the ranges.
    pub method: String,
    /// Which addresses, as typed.
    pub ranges: Vec<String>,
    /// Which not, as typed.
    pub exclusions: Vec<String>,
    /// How many addresses that is.
    pub addresses: u32,
    /// What it tries, SNMPv3 first.
    pub credentials: Vec<ScanCredential>,
    /// Its detection policy.
    pub policy: Named,
    /// Where devices go that are in no site's networks; `null` for All hosts.
    pub folder: Option<Named>,
    /// Packets a second.
    pub rate: i32,
    /// `daily`, `weekly` or `hours`; `null` when only a person starts it.
    pub repeat: Option<String>,
    /// `HH:MM`, in the time zone of All hosts.
    pub at_time: Option<String>,
    /// 1 (Monday) to 7.
    pub weekday: Option<i32>,
    /// Every so many hours.
    pub every_hours: Option<i32>,
    /// It looks for TLS certificates too, also those of hosts.
    pub certificates: bool,
    /// When it runs next by itself (Unix seconds).
    pub next_at: Option<i64>,
    /// Its newest run.
    pub last_run: Option<RunView>,
}

fn usual_method() -> String {
    "every".to_owned()
}

const fn usual_rate() -> i32 {
    200
}

/// What to write down about a scan.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ScanRequest {
    /// 1 to 100 characters, one of a kind.
    pub name: String,
    /// `every` or `neighbors`, see the scan.
    #[serde(default = "usual_method")]
    pub method: String,
    /// `10.20.0.0/24`, `10.20.0.5` or `10.20.0.5-10.20.0.90`; 65,536
    /// addresses at most.
    pub ranges: Vec<String>,
    /// What to leave out, written the same way.
    #[serde(default)]
    pub exclusions: Vec<String>,
    /// Addresses of the internet are in the ranges, and they are one's own.
    #[serde(default)]
    pub own_public: bool,
    /// Credentials to try, 10 at most. Each goes only where it may be used.
    #[serde(default)]
    pub credential_ids: Vec<i64>,
    /// Its detection policy.
    pub policy_id: i64,
    /// Where devices go that are in no site's networks.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// Packets a second, 10 to 1,000.
    #[serde(default = "usual_rate")]
    pub rate: i32,
    /// `daily`, `weekly` or `hours`; `null`: only when a person starts it.
    #[serde(default)]
    pub repeat: Option<String>,
    /// `HH:MM`, for `daily` and `weekly`.
    #[serde(default)]
    pub at_time: Option<String>,
    /// 1 (Monday) to 7, for `weekly`.
    #[serde(default)]
    pub weekday: Option<i32>,
    /// 1 to 168, for `hours`.
    #[serde(default)]
    pub every_hours: Option<i32>,
    /// Look for TLS certificates too, also those of hosts.
    #[serde(default)]
    pub certificates: bool,
}

/// Names of what scans use.
struct Names {
    folders: HashMap<i64, String>,
    policies: HashMap<i64, String>,
    credentials: Vec<credentials::CredentialChoice>,
}

impl Names {
    async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        let folders = crate::folders::views(&folders::list(conn).await?)
            .into_iter()
            .map(|f| {
                let path = f.path.join(" / ");
                (f.id, if path.is_empty() { f.name } else { path })
            })
            .collect();
        let policies = store::policies(conn).await?;
        Ok(Self {
            folders,
            policies: policies.into_iter().map(|p| (p.id, p.name)).collect(),
            credentials: credentials::choices(conn, &Scope::All, At::Anywhere, Use::Snmp).await?,
        })
    }

    fn view(&self, s: Scan, last: Option<Run>) -> ScanView {
        let f = s.fields;
        let name = |all: &HashMap<i64, String>, id: i64| Named {
            id,
            name: all.get(&id).cloned().unwrap_or_default(),
        };
        let mut credentials: Vec<ScanCredential> = f
            .credential_ids
            .iter()
            .filter_map(|id| self.credentials.iter().find(|c| c.id == *id))
            .map(|c| ScanCredential {
                id: c.id,
                name: c.name.clone(),
                kind: c.kind.clone(),
            })
            .collect();
        credentials.sort_by_key(|c| c.kind != "snmp_v3");
        ScanView {
            id: s.id,
            addresses: Ranges::read(&f.ranges, &f.exclusions).map_or(0, |r| r.len()),
            credentials,
            policy: name(&self.policies, f.policy_id),
            folder: f.folder_id.map(|id| name(&self.folders, id)),
            name: f.name,
            method: f.method,
            ranges: f.ranges,
            exclusions: f.exclusions,
            rate: f.rate,
            repeat: f.repeat,
            at_time: f.at_time,
            weekday: f.weekday,
            every_hours: f.every_hours,
            certificates: f.certificates,
            next_at: s.next_at,
            last_run: last.map(RunView::from),
        }
    }
}

fn scan_logged(s: &Scan, names: &Names) -> Value {
    let f = &s.fields;
    json!({
        "name": f.name, "method": f.method, "ranges": f.ranges, "exclusions": f.exclusions, "rate": f.rate,
        "policy": names.policies.get(&f.policy_id), "folder": f.folder_id.map(|id| names.folders.get(&id)),
        "credentials": f.credential_ids, "repeat": f.repeat, "at_time": f.at_time, "weekday": f.weekday,
        "every_hours": f.every_hours, "certificates": f.certificates,
    })
}

/// The lines that say something.
pub(super) fn lines(given: &[String]) -> Vec<String> {
    given
        .iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The body as fields, or everything that is wrong with it.
fn scan_fields(body: ScanRequest, names: &Names) -> Result<ScanFields, ApiError> {
    let mut wrong: BTreeMap<String, String> = BTreeMap::new();
    let mut no = |field: &str, why: String| {
        wrong.entry(field.to_owned()).or_insert(why);
    };
    let name = name(&body.name, 100).unwrap_or_else(|why| {
        no("name", why);
        String::new()
    });
    if !matches!(body.method.as_str(), "every" | "neighbors") {
        no("method", "It is every or neighbors.".to_owned());
    }
    let (ranges, exclusions) = (lines(&body.ranges), lines(&body.exclusions));
    if ranges.is_empty() {
        no("ranges", "Enter at least one range.".to_owned());
    } else if ranges.len() > MAX_LINES || exclusions.len() > MAX_LINES {
        no("ranges", format!("At most {MAX_LINES} ranges in one scan."));
    } else {
        match Ranges::read(&ranges, &exclusions) {
            Err(Wrong::Ranges(why)) => no("ranges", why),
            Err(Wrong::Exclusions(why)) => no("exclusions", why),
            Ok(r) => {
                if let Some(a) = r.public().filter(|_| !body.own_public) {
                    no(
                        "own_public",
                        format!("{a} is an address of the internet. Scan it only if it is yours."),
                    );
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    let credential_ids: Vec<i64> = body
        .credential_ids
        .into_iter()
        .filter(|id| seen.insert(*id))
        .collect();
    if credential_ids.len() > MAX_CREDENTIALS {
        no(
            "credential_ids",
            format!("At most {MAX_CREDENTIALS} credentials."),
        );
    }
    if credential_ids
        .iter()
        .any(|id| !names.credentials.iter().any(|c| c.id == *id))
    {
        no("credential_ids", "There is no such credential.".to_owned());
    }
    if !names.policies.contains_key(&body.policy_id) {
        no("policy_id", "Choose a detection policy.".to_owned());
    }
    if body.folder_id.is_some_and(|f| !names.folders.contains_key(&f)) {
        no("folder_id", "The folder was not found.".to_owned());
    }
    if !(10..=1000).contains(&body.rate) {
        no("rate", "10 to 1,000 packets a second.".to_owned());
    }
    let repeat = body.repeat.filter(|r| !r.is_empty());
    let (mut at_time, mut weekday, mut every_hours) = (None, None, None);
    if let Some(r) = repeat.as_deref() {
        if !matches!(r, "daily" | "weekly" | "hours") {
            no("repeat", "It is daily, weekly or hours.".to_owned());
        }
        if matches!(r, "daily" | "weekly") {
            let time = body.at_time.as_deref().and_then(|t| t.parse::<Time>().ok());
            at_time = time.map(|t| t.strftime("%H:%M").to_string());
            if at_time.is_none() {
                no("at_time", "Enter a time, such as 02:00.".to_owned());
            }
        }
        if r == "weekly" {
            weekday = body.weekday.filter(|d| (1..=7).contains(d));
            if weekday.is_none() {
                no("weekday", "Choose a day.".to_owned());
            }
        }
        if r == "hours" {
            every_hours = body.every_hours.filter(|h| (1..=168).contains(h));
            if every_hours.is_none() {
                no("every_hours", "Every 1 to 168 hours.".to_owned());
            }
        }
    }
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    Ok(ScanFields {
        name,
        method: body.method,
        ranges,
        exclusions,
        credential_ids,
        policy_id: body.policy_id,
        folder_id: body.folder_id,
        rate: body.rate,
        repeat,
        at_time,
        weekday,
        every_hours,
        certificates: body.certificates,
    })
}

fn scan_not_found() -> ApiError {
    ApiError::NotFound("The scan was not found.".to_owned())
}

fn scan_taken(e: StoreError) -> ApiError {
    if e.unique_violation() == Some(store::SCAN_TAKEN) {
        super::auth::field_error("name", "There is a scan with that name already.")
    } else {
        ApiError::internal(e)
    }
}

async fn scan_of(conn: &mut PgConnection, id: i64) -> Result<Scan, ApiError> {
    let all = store::scans(conn, Some(id)).await.map_err(ApiError::internal)?;
    all.into_iter().next().ok_or_else(scan_not_found)
}

/// A scan as it is now, with its newest run.
async fn shown(conn: &mut PgConnection, names: &Names, id: i64) -> Result<ScanView, ApiError> {
    let scan = scan_of(conn, id).await?;
    let runs = store::runs(conn, Some(id), 1).await.map_err(ApiError::internal)?;
    Ok(names.view(scan, runs.into_iter().next()))
}

/// All scans, with the newest run of each.
#[utoipa::path(get, path = "/api/v2/discovery/scans", tag = "discovery",
    responses((status = 200, body = [ScanView]), (status = 403, body = super::ErrorBody)))]
pub async fn scans(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<ScanView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let names = Names::load(&mut conn).await.map_err(ApiError::internal)?;
    let all = store::scans(&mut conn, None).await.map_err(ApiError::internal)?;
    let runs = store::runs(&mut conn, None, 1)
        .await
        .map_err(ApiError::internal)?;
    let mut last: HashMap<i64, Run> = runs.into_iter().map(|r| (r.scan_id, r)).collect();
    Ok(Json(
        all.into_iter()
            .map(|s| {
                let run = last.remove(&s.id);
                names.view(s, run)
            })
            .collect(),
    ))
}

/// Adds a scan. It sends nothing until it is started or its time comes.
#[utoipa::path(post, path = "/api/v2/discovery/scans", tag = "discovery", request_body = ScanRequest,
    responses((status = 201, body = ScanView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_scan(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ScanRequest>,
) -> Result<(StatusCode, Json<ScanView>), ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    let fields = scan_fields(body, &names)?;
    if store::scans(&mut tx, None)
        .await
        .map_err(ApiError::internal)?
        .len()
        >= MAX_SCANS
    {
        return Err(ApiError::Conflict(format!(
            "There are at most {MAX_SCANS} scans."
        )));
    }
    let zone = discovery::zone(&mut tx).await.map_err(ApiError::internal)?;
    let next = discovery::next_time(&fields, now(), &zone);
    let id = store::insert_scan(&mut tx, &fields, next)
        .await
        .map_err(scan_taken)?;
    let scan = scan_of(&mut tx, id).await?;
    let change = (None, Some(scan_logged(&scan, &names)));
    record(&mut tx, &caller, ("scan", id), ChangeAction::Create, change).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(names.view(scan, None))))
}

/// Changes a scan. A run that goes on ends as it began.
#[utoipa::path(put, path = "/api/v2/discovery/scans/{id}", tag = "discovery", request_body = ScanRequest,
    params(("id" = i64, Path, description = "Scan id")),
    responses((status = 200, body = ScanView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update_scan(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<ScanRequest>,
) -> Result<Json<ScanView>, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = scan_of(&mut tx, id).await?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    let fields = scan_fields(body, &names)?;
    let zone = discovery::zone(&mut tx).await.map_err(ApiError::internal)?;
    let when = |f: &ScanFields| (f.repeat.clone(), f.at_time.clone(), f.weekday, f.every_hours);
    // Every six hours stays so when only its name changes.
    let next = if when(&was.fields) == when(&fields) {
        was.next_at
    } else {
        discovery::next_time(&fields, now(), &zone)
    };
    store::update_scan(&mut tx, id, &fields, next)
        .await
        .map_err(scan_taken)?;
    let scan = scan_of(&mut tx, id).await?;
    let change = (Some(scan_logged(&was, &names)), Some(scan_logged(&scan, &names)));
    record(&mut tx, &caller, ("scan", id), ChangeAction::Update, change).await?;
    let view = shown(&mut tx, &names, id).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(view))
}

/// Deletes a scan, and stops it. What it found stays in the inbox.
#[utoipa::path(delete, path = "/api/v2/discovery/scans/{id}", tag = "discovery",
    params(("id" = i64, Path, description = "Scan id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove_scan(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = scan_of(&mut tx, id).await?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    store::delete_scan(&mut tx, id)
        .await
        .map_err(ApiError::internal)?;
    let change = (Some(scan_logged(&was, &names)), None);
    record(&mut tx, &caller, ("scan", id), ChangeAction::Delete, change).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Starts a scan now. Scans run one after the other.
#[utoipa::path(post, path = "/api/v2/discovery/scans/{id}/run", tag = "discovery",
    params(("id" = i64, Path, description = "Scan id")),
    responses((status = 200, body = ScanView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "It runs already, or cannot run", body = super::ErrorBody)))]
pub async fn run_scan(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ScanView>, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let scan = scan_of(&mut tx, id).await?;
    let all = store::policies(&mut tx).await.map_err(ApiError::internal)?;
    let actor = caller.actor();
    discovery::queue(&mut tx, &scan, &all, &actor.name)
        .await
        .map_err(|e| match e {
            ScanError::Not(why) => ApiError::Conflict(why),
            ScanError::Store(e) => ApiError::internal(e),
        })?
        .ok_or_else(|| ApiError::Conflict("This scan is running already.".to_owned()))?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    let view = shown(&mut tx, &names, id).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    let detail = json!({ "name": scan.fields.name, "ranges": scan.fields.ranges });
    noted(&state, &caller, "scan.start", id, detail).await?;
    discovery::wake();
    Ok(Json(view))
}

/// Stops a scan that runs or waits. What it found until now stays.
#[utoipa::path(post, path = "/api/v2/discovery/scans/{id}/stop", tag = "discovery",
    params(("id" = i64, Path, description = "Scan id")),
    responses((status = 200, body = ScanView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "It does not run", body = super::ErrorBody)))]
pub async fn stop_scan(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ScanView>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let scan = scan_of(&mut conn, id).await?;
    if !store::stop(&mut conn, id, now())
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict("This scan is not running.".to_owned()));
    }
    let names = Names::load(&mut conn).await.map_err(ApiError::internal)?;
    let view = shown(&mut conn, &names, id).await?;
    drop(conn);
    noted(
        &state,
        &caller,
        "scan.stop",
        id,
        json!({ "name": scan.fields.name }),
    )
    .await?;
    Ok(Json(view))
}

async fn noted(
    state: &AppState,
    caller: &Caller,
    action: &'static str,
    id: i64,
    detail: Value,
) -> Result<(), ApiError> {
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("scan", &id.to_string())),
        detail,
    };
    state
        .store
        .audit(&caller.actor(), &caller.origin(), &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// The newest 30 runs of a scan.
#[utoipa::path(get, path = "/api/v2/discovery/scans/{id}/runs", tag = "discovery",
    params(("id" = i64, Path, description = "Scan id")),
    responses((status = 200, body = [RunView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn scan_runs(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<RunView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    scan_of(&mut conn, id).await?;
    let runs = store::runs(&mut conn, Some(id), RUNS)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(runs.into_iter().map(RunView::from).collect()))
}
