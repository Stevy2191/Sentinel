//! `/api/v2/outside`: services of others that people here depend on, and
//! whose trouble it is when one fails (phase 4, F9). Developer notes:
//! `v2/docs/dev/outside-services.md`.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_state::ServiceState;
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::outside::{self as store, Check};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::hosts::host_error;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::hosts::{CheckMode, HostInput, HostKind, Hosts};
use crate::outside::check::{self, web_address};
use crate::outside::day::{Line, Piece, worst};
use crate::outside::feed::Edition;
use crate::outside::known::{KNOWN, Known};
use crate::outside::verdict::{Signs, Verdict, others, verdict};
use crate::services::{ServiceInput, ServiceKind, Services};
use crate::triggers::now;

const DAY: i64 = 86_400;
/// Most own checks of a new service.
const MAX_CHECKS: usize = 10;
/// Longest search for a feed.
const LOOK: Duration = Duration::from_secs(30);
/// What the check of the vendor's status is called.
const VENDOR: &str = "Vendor status";

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/known", get(known))
        .route("/look", post(look))
        .route("/check-now", post(check_now))
        .route("/{host}", put(change).delete(forget))
        .route("/{host}/route", get(super::outside_routes::history))
        .route("/{host}/route/{id}", get(super::outside_routes::one))
}

/// What the vendor says.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VendorSays {
    /// Id of the service that asks its status page.
    pub service_id: i64,
    /// `OK`, `WARNING`, `CRITICAL` or `UNKNOWN`; null before the first time.
    pub state: Option<String>,
    /// In words (untrusted text).
    pub says: Option<String>,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
    /// When it was last asked (Unix seconds).
    pub at: Option<i64>,
}

/// One of Sentinel's own checks.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OwnCheck {
    /// Id of the service; null for the host's own check.
    pub service_id: Option<i64>,
    /// Name; empty for the host's own check.
    pub name: String,
    /// Its state; null before the first result.
    pub state: Option<String>,
    /// `soft` while it is still being confirmed, then `hard`.
    pub state_type: Option<String>,
    /// What it said (untrusted text).
    pub output: Option<String>,
    /// How long the answer took (ms), in the last ten minutes.
    pub now_ms: Option<f64>,
    /// How long it usually takes (ms), over the last week.
    pub usual_ms: Option<f64>,
}

/// An outside service.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OutsideService {
    /// Its host.
    pub host: HostRef,
    /// `enabled`, `disabled` or `paused`.
    pub state: String,
    /// What stops working here without it.
    pub affects: String,
    /// The status page for people; empty without one.
    pub page: String,
    /// Sentinel follows the way to it.
    pub follow_route: bool,
    /// What the vendor says; null without a status feed.
    pub theirs: Option<VendorSays>,
    /// Sentinel's own checks that are turned on.
    pub ours: Vec<OwnCheck>,
    /// Whose trouble it is.
    pub verdict: Verdict,
    /// So many of the other outside services fail from here too.
    pub others_failing: usize,
    /// Of so many whose vendor reports no trouble.
    pub others: usize,
    /// Since when something is wrong (Unix seconds); null when all is fine.
    pub since: Option<i64>,
    /// Open problems on its host.
    pub problems: i64,
    /// Those that need someone, the worst first, at most 50: without
    /// suppressed ones, symptoms and planned work.
    pub open: Vec<OpenProblem>,
    /// Sentinel's own checks in the last 24 hours.
    pub day: Vec<Piece>,
}

/// An open problem of an outside service.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OpenProblem {
    /// Id.
    pub id: i64,
    /// `information`, `warning`, `average`, `high` or `disaster`.
    pub severity: String,
    /// Since when (Unix seconds).
    pub opened: i64,
    /// Who acknowledged it; null when nobody did.
    pub by: Option<String>,
}

fn is_vendor(c: &Check) -> bool {
    c.kind == ServiceKind::Vendor.as_str()
}

/// Whether a check says that something is wrong. A state that is still being
/// confirmed does not count yet; one that could not tell says nothing.
fn wrong(state: Option<&str>, kind: Option<&str>) -> Option<bool> {
    match state? {
        "OK" | "UP" => Some(false),
        "WARNING" | "CRITICAL" | "DOWN" => Some(kind == Some("hard")),
        _ => None,
    }
}

/// From the kind, state and state type of each check that is on.
fn signs<'a>(checks: impl Iterator<Item = (&'a str, Option<&'a str>, Option<&'a str>)>) -> Signs {
    let mut out = Signs {
        theirs: None,
        ours: None,
    };
    for (kind, state, state_type) in checks {
        let side = if kind == ServiceKind::Vendor.as_str() {
            &mut out.theirs
        } else {
            &mut out.ours
        };
        *side = (*side).max(wrong(state, state_type));
    }
    out
}

/// The hosts whose problems are somebody else's: all outside services but
/// those where it looks like this side.
pub(super) async fn elsewhere(conn: &mut PgConnection) -> Result<Vec<i64>, ApiError> {
    let hosts = store::hosts(conn).await.map_err(ApiError::internal)?;
    if hosts.is_empty() {
        return Ok(hosts);
    }
    let checks = store::states(conn).await.map_err(ApiError::internal)?;
    let all: Vec<Signs> = hosts
        .iter()
        .map(|h| {
            signs(
                checks
                    .iter()
                    .filter(|c| c.host_id == *h)
                    .map(|c| (c.kind.as_str(), c.state.as_deref(), c.state_type.as_deref())),
            )
        })
        .collect();
    Ok(hosts
        .into_iter()
        .enumerate()
        .filter(|(i, _)| verdict(&all, *i) != Verdict::Us)
        .map(|(_, h)| h)
        .collect())
}

/// Every outside service you may see, with the verdict on each.
#[utoipa::path(get, path = "/api/v2/outside", tag = "outside services",
    responses((status = 200, body = [OutsideService]), (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<OutsideService>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::list(&mut conn).await.map_err(ApiError::internal)?;
    let hosts: Vec<i64> = all.iter().map(|o| o.host_id).collect();
    let checks = store::checks(&mut conn, &hosts)
        .await
        .map_err(ApiError::internal)?;
    let to = now();
    let mut lines: HashMap<(i64, String), Line> = HashMap::new();
    for c in store::changes(&mut conn, &hosts, to - DAY)
        .await
        .map_err(ApiError::internal)?
    {
        let line = lines.entry((c.host_id, c.service)).or_default();
        if c.at < to - DAY {
            line.first = Some(c.state);
        } else {
            line.changes.push((c.at, c.state));
        }
    }
    // The verdict looks at all of them, also at those one may not see.
    let on: Vec<Vec<&Check>> = all
        .iter()
        .map(|o| {
            let on = |c: &&Check| c.host_id == o.host_id && c.on == "enabled" && o.state == "enabled";
            checks.iter().filter(on).collect()
        })
        .collect();
    let signs: Vec<Signs> = on
        .iter()
        .map(|mine| {
            signs(
                mine.iter()
                    .map(|c| (c.kind.as_str(), c.state.as_deref(), c.state_type.as_deref())),
            )
        })
        .collect();
    let mut out = Vec::new();
    for (i, (o, mine)) in all.into_iter().zip(&on).enumerate() {
        if !caller.access.scope.sees_folder(o.folder_id) {
            continue;
        }
        let ours: Vec<&Check> = mine.iter().copied().filter(|c| !is_vendor(c)).collect();
        let day: Vec<Line> = ours
            .iter()
            .map(|c| {
                lines.remove(&(o.host_id, c.service.clone())).unwrap_or(Line {
                    first: c.state.clone(),
                    changes: Vec::new(),
                })
            })
            .collect();
        let (others_failing, others) = others(&signs, i);
        out.push(OutsideService {
            verdict: verdict(&signs, i),
            others_failing,
            others,
            since: mine
                .iter()
                .filter(|c| wrong(c.state.as_deref(), c.state_type.as_deref()) == Some(true))
                .filter_map(|c| c.since)
                .min(),
            theirs: mine.iter().find(|c| is_vendor(c)).and_then(|c| {
                Some(VendorSays {
                    service_id: c.service_id?,
                    state: c.state.clone(),
                    says: c.output.clone(),
                    since: c.since,
                    at: c.last_check,
                })
            }),
            ours: ours
                .into_iter()
                .map(|c| OwnCheck {
                    service_id: c.service_id,
                    name: c.service.clone(),
                    state: c.state.clone(),
                    state_type: c.state_type.clone(),
                    output: c.output.clone(),
                    now_ms: c.now_ms,
                    usual_ms: c.usual_ms,
                })
                .collect(),
            day: worst(&day, to - DAY, to),
            host: HostRef {
                id: o.host_id,
                name: o.host,
            },
            state: o.state,
            affects: o.affects,
            page: o.page,
            follow_route: o.follow,
            problems: o.problems,
            open: serde_json::from_value(o.open).map_err(ApiError::internal)?,
        });
    }
    Ok(Json(out))
}

/// The built-in list of services to add.
#[utoipa::path(get, path = "/api/v2/outside/known", tag = "outside services",
    responses((status = 200, body = [Known]), (status = 401, body = super::ErrorBody)))]
pub async fn known(_caller: Caller) -> Json<&'static [Known]> {
    Json(KNOWN)
}

/// A link that a person gave.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedLink {
    /// A status page or its feed.
    pub link: String,
}

/// A part of a service, as its vendor names it.
#[derive(Debug, Serialize, ToSchema)]
pub struct FeedPart {
    /// Its name.
    pub name: String,
    /// How it is.
    #[schema(value_type = String, example = "OK")]
    pub state: ServiceState,
    /// It stands for a whole product, with every part in it.
    pub product: bool,
    /// The edition it belongs to, when the feed has several.
    pub edition: Option<Edition>,
}

/// What was found behind the link.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundFeed {
    /// The feed's address, for `feed.url` of a new service.
    pub url: String,
    /// How the whole service is now.
    #[schema(value_type = String, example = "OK")]
    pub state: ServiceState,
    /// In words (untrusted text).
    pub says: String,
    /// The parts one can choose; empty when the feed only has notices.
    pub parts: Vec<FeedPart>,
    /// The regions one can choose; empty when the feed does not say where
    /// trouble is.
    pub regions: Vec<&'static str>,
}

/// Finds the status feed behind a link and reads it once.
#[utoipa::path(post, path = "/api/v2/outside/look", tag = "outside services", request_body = FeedLink,
    responses((status = 200, body = FoundFeed), (status = 403, body = super::ErrorBody),
              (status = 422, description = "No feed there", body = super::ErrorBody)))]
pub async fn look(caller: Caller, ApiJson(body): ApiJson<FeedLink>) -> Result<Json<FoundFeed>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let link = body.link.trim();
    let link = if link.contains("://") {
        link.to_owned()
    } else {
        format!("https://{link}")
    };
    let link = web_address(&link)
        .filter(|_| link.len() <= 2000)
        .ok_or_else(|| field_error("link", "Enter the web address of a status page."))?;
    let (url, feed) = tokio::time::timeout(LOOK, check::look(&link))
        .await
        .unwrap_or_else(|_| Err("The page takes too long to answer.".to_owned()))
        .map_err(|why| field_error("link", &why))?;
    let (state, says) = feed.judge(&[], now());
    Ok(Json(FoundFeed {
        url,
        state,
        says,
        parts: feed
            .parts()
            .iter()
            .map(|p| FeedPart {
                name: p.name.clone(),
                state: p.state,
                product: p.product,
                edition: p.edition,
            })
            .collect(),
        regions: feed.regions().to_vec(),
    }))
}

/// What a person writes about an outside service.
#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OutsideNotes {
    /// What stops working here without it, at most 200 characters.
    #[serde(default)]
    pub affects: String,
    /// The status page for people; empty without one.
    #[serde(default)]
    pub page: String,
    /// Follow the way to it, step by step.
    #[serde(default = "yes")]
    pub follow_route: bool,
}

fn yes() -> bool {
    true
}

/// The status feed to watch.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedChoice {
    /// Its address, as `/outside/look` found it.
    pub url: String,
    /// Only these parts count; in a feed of notices, only notices with one of
    /// these words. All when empty.
    #[serde(default)]
    pub parts: Vec<String>,
    /// Only this edition counts, when the feed has several.
    #[serde(default)]
    pub edition: Option<Edition>,
    /// Only trouble in these regions counts. All when empty.
    #[serde(default)]
    pub regions: Vec<String>,
}

/// A new outside service.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewOutside {
    /// Name of its host (unique).
    pub name: String,
    /// The folder of the host.
    pub folder_id: i64,
    /// What Sentinel checks itself, at most 10: web pages to load
    /// (`https://…`), and addresses or DNS names to ping.
    #[serde(default)]
    pub checks: Vec<String>,
    /// Its status feed.
    #[serde(default)]
    pub feed: Option<FeedChoice>,
    /// What stops working here without it, at most 200 characters.
    #[serde(default)]
    pub affects: String,
    /// The status page for people.
    #[serde(default)]
    pub page: String,
}

/// The texts as they are kept.
fn notes(affects: &str, page: &str, follow_route: bool) -> Result<OutsideNotes, ApiError> {
    let affects = affects.trim();
    if affects.chars().count() > 200 || affects.chars().any(char::is_control) {
        return Err(field_error("affects", "Use at most 200 characters."));
    }
    let page = page.trim();
    if !page.is_empty() && (page.len() > 2000 || web_address(page).is_none()) {
        return Err(field_error(
            "page",
            "Enter a web address that starts with https://.",
        ));
    }
    Ok(OutsideNotes {
        affects: affects.to_owned(),
        page: page.to_owned(),
        follow_route,
    })
}

/// Good answers of a vendor's web page. Many refuse a program, or want a
/// sign-in: that they say so shows that they work (migration 0156 has the
/// same). A missing page (404) and trouble of theirs (5xx) still count.
const ANSWERS: &str = "200-399,401,403,405,406,417,429";

/// A check that Sentinel does itself, and the host it is about.
fn own_check(text: &str) -> Result<(ServiceInput, String), ApiError> {
    let input = |name: &str, kind, params| ServiceInput {
        name: name.to_owned(),
        kind,
        params,
        secrets: BTreeMap::default(),
    };
    if text.contains("://") {
        let url = web_address(text)
            .ok_or_else(|| field_error("checks", &format!("{text} is not a web address.")))?;
        let host = url.host_str().unwrap_or_default().to_owned();
        let params = json!({ "url": text, "status_codes": ANSWERS });
        return Ok((input(&host, ServiceKind::Http, params), host));
    }
    let plain = text.parse::<IpAddr>().is_ok()
        || (text.contains('.')
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')));
    if !plain {
        return Err(field_error(
            "checks",
            &format!("{text} is not a web address with https://, an address or a DNS name."),
        ));
    }
    Ok((
        input(text, ServiceKind::Latency, json!({ "target": text })),
        text.to_owned(),
    ))
}

/// Adds an outside service: a host with its checks.
#[utoipa::path(post, path = "/api/v2/outside", tag = "outside services", request_body = NewOutside,
    responses((status = 201, body = HostRef), (status = 403, body = super::ErrorBody),
              (status = 409, description = "The name is taken", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<NewOutside>,
) -> Result<(StatusCode, Json<HostRef>), ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let notes = notes(&body.affects, &body.page, true)?;
    let mut checks: Vec<&str> = Vec::new();
    for c in body.checks.iter().map(|c| c.trim()).filter(|c| !c.is_empty()) {
        if !checks.contains(&c) {
            checks.push(c);
        }
    }
    if checks.is_empty() && body.feed.is_none() {
        return Err(field_error(
            "checks",
            "Enter a web page or an address to check, or choose a status page.",
        ));
    }
    if checks.len() > MAX_CHECKS {
        return Err(field_error("checks", &format!("At most {MAX_CHECKS} checks.")));
    }
    let mut services: Vec<ServiceInput> = Vec::new();
    let mut first = None;
    for c in checks {
        let (mut service, at) = own_check(c)?;
        // Two pages of one site.
        let taken = |s: &ServiceInput| s.name.eq_ignore_ascii_case(&service.name);
        if services.iter().any(taken) {
            c.trim_start_matches("https://")
                .trim_start_matches("http://")
                .chars()
                .take(128)
                .collect::<String>()
                .clone_into(&mut service.name);
        }
        first.get_or_insert(at);
        services.push(service);
    }
    if let Some(feed) = &body.feed {
        let mut params = json!({ "url": feed.url.trim(), "parts": feed.parts });
        if let Some(edition) = feed.edition {
            params["edition"] = json!(edition);
        }
        if !feed.regions.is_empty() {
            params["regions"] = json!(feed.regions);
        }
        services.push(ServiceInput {
            name: VENDOR.to_owned(),
            kind: ServiceKind::Vendor,
            params,
            secrets: BTreeMap::default(),
        });
    }
    let address = first.as_ref().filter(|f| f.parse::<IpAddr>().is_ok()).cloned();
    let input = HostInput {
        name: body.name,
        kind: Some(HostKind::Website),
        dns_name: first.filter(|_| address.is_none()),
        address,
        addresses: Vec::new(),
        check_mode: CheckMode::None,
        check_port: None,
        check_target: None,
        notes: String::new(),
        links: Vec::new(),
    };
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let (host, _) = Hosts::new(state.store.clone())
        .create_with_services_in(
            &mut tx,
            &caller.access,
            body.folder_id,
            &input,
            ((&maker, &services), None),
            (&caller.actor(), &caller.origin()),
        )
        .await
        .map_err(host_error)?;
    store::save(&mut tx, host.id, &notes.affects, &notes.page, notes.follow_route)
        .await
        .map_err(ApiError::internal)?;
    record(&mut tx, &caller, (host.id, &host.name), None, Some(&notes)).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    super::services::nudge(&state).await;
    let made = HostRef {
        id: host.id,
        name: host.name,
    };
    Ok((StatusCode::CREATED, Json(made)))
}

async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    (id, name): (i64, &str),
    before: Option<&OutsideNotes>,
    after: Option<&OutsideNotes>,
) -> Result<(), ApiError> {
    let view = |n: &OutsideNotes| -> Value {
        json!({ "name": name, "host_id": id, "affects": n.affects, "page": n.page, "follow_route": n.follow_route })
    };
    let change = Change {
        object_type: "outside_service",
        object_id: &id.to_string(),
        action: match (before, after) {
            (None, _) => ChangeAction::Create,
            (_, None) => ChangeAction::Delete,
            _ => ChangeAction::Update,
        },
        before: before.map(view),
        after: after.map(view),
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// The service as it is, when the caller may change it.
async fn mine(
    state: &AppState,
    conn: &mut PgConnection,
    caller: &Caller,
    host: i64,
) -> Result<(String, OutsideNotes), ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
    let not_found = || ApiError::NotFound("The outside service was not found.".to_owned());
    let (affects, page, follow_route) = store::get(conn, host)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    let name = Hosts::new(state.store.clone())
        .get(&caller.access.scope, host)
        .await
        .map_err(host_error)?
        .name;
    Ok((
        name,
        OutsideNotes {
            affects,
            page,
            follow_route,
        },
    ))
}

/// Changes what is written about an outside service. Its checks are changed
/// like those of any host.
#[utoipa::path(put, path = "/api/v2/outside/{host}", tag = "outside services", request_body = OutsideNotes,
    params(("host" = i64, Path, description = "Id of its host")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn change(
    State(state): State<AppState>,
    caller: Caller,
    Path(host): Path<i64>,
    ApiJson(body): ApiJson<OutsideNotes>,
) -> Result<StatusCode, ApiError> {
    let after = notes(&body.affects, &body.page, body.follow_route)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let (name, before) = mine(&state, &mut tx, &caller, host).await?;
    store::save(&mut tx, host, &after.affects, &after.page, after.follow_route)
        .await
        .map_err(ApiError::internal)?;
    record(&mut tx, &caller, (host, &name), Some(&before), Some(&after)).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a service off the page. Its host stays, with its checks.
#[utoipa::path(delete, path = "/api/v2/outside/{host}", tag = "outside services",
    params(("host" = i64, Path, description = "Id of its host")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn forget(
    State(state): State<AppState>,
    caller: Caller,
    Path(host): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let (name, before) = mine(&state, &mut tx, &caller, host).await?;
    store::forget(&mut tx, host).await.map_err(ApiError::internal)?;
    record(&mut tx, &caller, (host, &name), Some(&before), None).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Runs the checks of all outside services you may see now.
#[utoipa::path(post, path = "/api/v2/outside/check-now", tag = "outside services",
    responses((status = 202, body = super::hosts::CheckNowReply), (status = 403, body = super::ErrorBody),
              (status = 503, body = super::ErrorBody)))]
pub async fn check_now(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<(StatusCode, Json<super::hosts::CheckNowReply>), ApiError> {
    caller.require(Permission::ProblemsAct)?;
    let Some(checks) = &state.checks else {
        return Err(ApiError::Unavailable(
            "Checks are not running on this server.".to_owned(),
        ));
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::list(&mut conn).await.map_err(ApiError::internal)?;
    drop(conn);
    let mut queued = 0;
    for o in all {
        let may = caller
            .require_on_host(&state.store, Permission::ProblemsAct, o.host_id)
            .await;
        if may.is_ok() {
            queued += checks.check_now(o.host_id).await;
        }
    }
    Ok((StatusCode::ACCEPTED, Json(super::hosts::CheckNowReply { queued })))
}
