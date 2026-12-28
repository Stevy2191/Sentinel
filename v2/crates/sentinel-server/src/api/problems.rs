//! `/api/v2/problems`: every problem in reach, one page at a time, its
//! timeline, and what people do with it; and notes on hosts and services.
//! Everyone who sees a host sees its problems; working on them needs
//! `problems.act` on the host. Developer notes: `v2/docs/dev/problems.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use sentinel_store::problem_list::{self, Filter, Row, SEVERITIES, Sort};
use sentinel_store::{comments, host_parents, hosts, problems, services};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::{Direction, HostRef, SiteRef, folders, ids};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::csv::Csv;
use crate::help::ServiceRunbook;
use crate::problems::{ActionRequest, ActionResult, ProblemError};
use crate::tickets::TicketState;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 500;
/// The most rows in one download.
const MAX_EXPORT: i64 = 100_000;

/// The `/api/v2/problems` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/actions", post(act))
        .route("/{id}", get(read))
        .route("/{id}/events", get(events))
        .route("/{id}/symptoms", get(symptoms))
        .route("/{id}/ticket", get(ticket))
        .route("/{id}/runbook", get(runbook))
}

/// The file, beside the routes above.
pub fn csv_routes() -> Router<AppState> {
    Router::new().route("/problems.csv", get(csv))
}

/// Notes, nested under hosts.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/comments", get(list_comments).post(add_comment))
}

/// Notes by id.
pub fn comment_routes() -> Router<AppState> {
    Router::new().route("/{id}", delete(remove_comment))
}

/// Which problems.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct ProblemParams {
    /// Text to find in the host, service, trigger, output and ticket.
    pub q: Option<String>,
    /// `open` (default), `closed`, `all`, or `unfinished`: open ones and
    /// those that need a fix note.
    pub state: Option<String>,
    /// Severities, comma-separated: `disaster`, `high`, `average`,
    /// `warning`, `information`.
    pub severity: Option<String>,
    /// Only this folder or site and everything below it.
    pub folder_id: Option<i64>,
    /// Only hosts with these tags: ids of tag choices, comma-separated.
    pub tag: Option<String>,
    /// Only hosts of this host group.
    pub host_group: Option<i64>,
    /// Only this host.
    pub host_id: Option<i64>,
    /// Only this service.
    pub service_id: Option<i64>,
    /// `true`: only acknowledged ones; `false`: only those nobody has.
    pub acked: Option<bool>,
    /// `true`: only suppressed ones; `false`: without them.
    pub suppressed: Option<bool>,
    /// `true`: only those in downtime now (closed ones: that opened in one);
    /// `false`: without them.
    pub in_downtime: Option<bool>,
    /// `true`: only symptoms of other problems (a service of a host that is
    /// down, a host behind one that is); `false`: without them.
    pub symptoms: Option<bool>,
    /// `true`: only those of outside services; `false`: without them. While
    /// it looks like this side ("us"), they count as your own.
    pub outside: Option<bool>,
    /// Those of outside services come after all others, whatever the order.
    pub own_first: Option<bool>,
    /// Closed ones only if they were open in the last this many hours.
    pub hours: Option<i32>,
    /// `severity` (default: open first, worst first, then the newest),
    /// `opened`, `host`, `duration` or `closed` (when it ended).
    pub sort: Option<String>,
    /// `asc` (default) or `desc`.
    #[param(inline)]
    pub dir: Option<Direction>,
    /// Rows to return, 1 to 500 (default 50).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

/// One page of problems.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProblemPage {
    /// The page's rows.
    pub items: Vec<ProblemView>,
    /// How many match in all.
    pub total: i64,
    /// How many match per severity, leaving out the `severity` filter.
    pub severities: BTreeMap<String, i64>,
    /// How many of these are of outside services.
    pub outside: BTreeMap<String, i64>,
}

/// A problem.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProblemView {
    /// Id.
    pub id: i64,
    /// Its host.
    pub host: HostRef,
    /// It is of an outside service, and does not look like this side.
    pub outside: bool,
    /// The host was deleted; this is what it was called. The problem is
    /// closed and only its history is left.
    pub host_deleted: bool,
    /// The host's site.
    pub site: Option<SiteRef>,
    /// Service name; empty for the host itself.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// Trigger name; empty for the check's own state.
    pub trigger: String,
    /// The trigger's id, if it still exists.
    pub trigger_id: Option<i64>,
    /// The check's state now, such as `critical` or `down`; null for a
    /// trigger's problem and for closed ones.
    pub state: Option<String>,
    /// `information`, `warning`, `average`, `high` or `disaster`.
    pub severity: String,
    /// The check's own severity, when a person set another.
    pub check_severity: Option<String>,
    /// What the check says (untrusted text).
    pub output: String,
    /// Started (RFC 3339).
    pub opened_at: String,
    /// Ended; null while open.
    pub closed_at: Option<String>,
    /// Why it ended.
    pub close_note: String,
    /// Who closed it by hand.
    pub closed_by: Option<String>,
    /// How long it has lasted, or lasted (seconds).
    pub seconds: i64,
    /// Times raised while open.
    pub times_fired: i32,
    /// How often this happened in the last 7 days, with this one.
    pub fired_7d: i64,
    /// Who has it; null when nobody does.
    pub acknowledged: Option<Acknowledged>,
    /// Nobody is told until then.
    pub suppressed_until: Option<String>,
    /// Its host or service is in downtime now; null when not.
    pub downtime: Option<InDowntime>,
    /// The problem that causes this one: nobody is told about a symptom.
    /// Null for a problem of its own.
    pub root: Option<RootProblem>,
    /// Open problems this one causes (`/problems/{id}/symptoms`).
    pub symptoms: i64,
    /// Hosts that cannot be reached because of this one.
    pub hosts_cut_off: i64,
    /// It opened in downtime, so it does not count in reports.
    pub opened_in_downtime: bool,
    /// Its ticket at the service desk.
    pub ticket: Option<Ticket>,
    /// It is over, but its ticket stays open until someone says what fixed
    /// it: a comment with `fixed`.
    pub needs_fix: bool,
    /// What fixed it, as a person wrote (untrusted text).
    pub fix: Option<String>,
    /// Comments people left.
    pub comments: i64,
    /// Its trigger allows closing it by hand.
    pub manual_close: bool,
}

/// An acknowledgement.
#[derive(Debug, Serialize, ToSchema)]
pub struct Acknowledged {
    /// When (RFC 3339).
    pub at: String,
    /// Who.
    pub by: String,
    /// Until it closes, not only until the state changes.
    pub sticky: bool,
    /// No further escalation meanwhile.
    pub stops_escalation: bool,
    /// From the start to the acknowledgement (seconds).
    pub after_seconds: i64,
}

/// The problem behind a symptom.
#[derive(Debug, Serialize, ToSchema)]
pub struct RootProblem {
    /// Problem id.
    pub id: i64,
    /// Its host.
    pub host: HostRef,
}

/// What a problem causes.
#[derive(Debug, Serialize, ToSchema)]
pub struct Symptoms {
    /// Open problems, worst first (at most 500).
    pub problems: Vec<SymptomView>,
    /// Hosts that cannot be reached, by name (at most 500).
    pub hosts: Vec<HostRef>,
}

/// A problem caused by another.
#[derive(Debug, Serialize, ToSchema)]
pub struct SymptomView {
    /// Id.
    pub id: i64,
    /// Its host.
    pub host: HostRef,
    /// Service name; empty for the host itself.
    pub service: String,
    /// Trigger name; empty for the check's own state.
    pub trigger: String,
    /// Severity.
    pub severity: String,
}

/// The downtime something is in.
#[derive(Debug, Serialize, ToSchema)]
pub struct InDowntime {
    /// Downtime id.
    pub id: i64,
    /// Until (RFC 3339).
    pub until: String,
}

/// A ticket.
#[derive(Debug, Serialize, ToSchema)]
pub struct Ticket {
    /// Number or name.
    pub number: String,
    /// Its address.
    pub url: Option<String>,
}

impl From<Row> for ProblemView {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            host: HostRef {
                id: r.host_id,
                name: r.host,
            },
            outside: r.outside,
            host_deleted: r.host_deleted,
            site: r.site_id.zip(r.site).map(|(id, name)| SiteRef { id, name }),
            service: r.service,
            service_id: r.service_id,
            trigger: r.trigger,
            trigger_id: r.trigger_id,
            state: r.state,
            severity: r.severity,
            check_severity: r.check_severity,
            output: r.output,
            opened_at: r.opened_at,
            closed_at: r.closed_at,
            close_note: r.close_note,
            closed_by: r.closed_by,
            seconds: r.seconds,
            times_fired: r.times_fired,
            fired_7d: r.fired_7d,
            acknowledged: r.acked_at.zip(r.acked_by).map(|(at, by)| Acknowledged {
                at,
                by,
                sticky: r.ack_sticky,
                stops_escalation: r.ack_stops_escalation,
                after_seconds: r.ack_seconds.unwrap_or_default(),
            }),
            suppressed_until: r.suppressed_until,
            downtime: r
                .downtime_id
                .zip(r.downtime_until)
                .map(|(id, until)| InDowntime { id, until }),
            root: r
                .root_id
                .zip(r.root_host_id.zip(r.root_host))
                .map(|(id, (host, name))| RootProblem {
                    id,
                    host: HostRef { id: host, name },
                }),
            symptoms: r.symptoms,
            hosts_cut_off: r.hosts_cut_off,
            opened_in_downtime: r.opened_in_downtime,
            ticket: r.ticket.map(|number| Ticket {
                number,
                url: r.ticket_url,
            }),
            needs_fix: r.needs_fix,
            fix: r.fix,
            comments: r.comments,
            manual_close: r.manual_close,
        }
    }
}

/// An entry of a problem's timeline.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProblemEvent {
    /// Id.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// `opened`, `severity`, `closed`, `acknowledged`, `unacknowledged`,
    /// `comment`, `suppressed`, `unsuppressed`, `ticket`, `symptom` (another
    /// problem causes it), `cause_over`, `alert` (people were told) or
    /// `alert_failed`.
    pub kind: String,
    /// Who; null for Sentinel itself.
    pub by: Option<String>,
    /// What the check said or the person wrote (untrusted text).
    pub text: String,
    /// More, by kind: `{from, to}` for `severity`, `{until}` for
    /// `suppressed`, `{ticket, url}` for `ticket`, `{problem, host}` for
    /// `symptom` and `cause_over`; `{action, step, times, last_at, people:
    /// [{name, channels}], reason}` for `alert` (`reason`: why nobody;
    /// `recovery` instead of a step when it was over); `{person, channel,
    /// error}` for `alert_failed`.
    #[schema(value_type = Object)]
    pub detail: Value,
}

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.to_owned())
}

fn not_found() -> ApiError {
    ApiError::NotFound("The problem was not found.".to_owned())
}

/// The hosts `host_id`, `tag` and `host_group` come down to; `None` is all.
async fn chosen_hosts(conn: &mut PgConnection, p: &ProblemParams) -> Result<Option<Vec<i64>>, ApiError> {
    let mut chosen: Option<Vec<i64>> = p.host_id.map(|h| vec![h]);
    let mut narrow = |found: Vec<i64>| {
        chosen = Some(match chosen.take() {
            None => found,
            Some(c) => c.into_iter().filter(|h| found.contains(h)).collect(),
        });
    };
    let tags = ids(p.tag.as_deref())?;
    if !tags.is_empty() {
        narrow(
            crate::tags::hosts_with(conn, &tags)
                .await
                .map_err(ApiError::internal)?,
        );
    }
    if let Some(group) = p.host_group {
        let members = crate::host_groups::HostGroups::membership(conn)
            .await
            .map_err(ApiError::internal)?;
        narrow(
            members
                .get(&group)
                .map(|m| m.iter().copied().collect())
                .unwrap_or_default(),
        );
    }
    Ok(chosen)
}

impl ProblemParams {
    fn open(&self) -> Result<Option<bool>, ApiError> {
        match self.state.as_deref() {
            None | Some("" | "open" | "unfinished") => Ok(Some(true)),
            Some("closed") => Ok(Some(false)),
            Some("all") => Ok(None),
            Some(_) => Err(bad("state must be open, closed, all or unfinished.")),
        }
    }

    fn severities(&self) -> Result<Option<Vec<String>>, ApiError> {
        let Some(text) = self.severity.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let all: Vec<String> = text.split(',').map(|s| s.trim().to_owned()).collect();
        if all.iter().any(|s| !SEVERITIES.contains(&s.as_str())) {
            return Err(ApiError::BadRequest(format!(
                "severity must be some of {}.",
                SEVERITIES.join(", ")
            )));
        }
        Ok(Some(all))
    }

    fn sort(&self) -> Result<Sort, ApiError> {
        match &self.sort {
            None => Ok(Sort::Severity),
            Some(s) => serde_json::from_value(Value::String(s.clone()))
                .map_err(|_| bad("sort must be one of severity, opened, host, duration, closed.")),
        }
    }

    fn limits(&self) -> Result<(i64, i64), ApiError> {
        let (limit, offset) = (self.limit.unwrap_or(DEFAULT_LIMIT), self.offset.unwrap_or(0));
        if !(1..=MAX_LIMIT).contains(&limit) || offset < 0 {
            return Err(bad("limit must be 1 to 500, and offset 0 or more."));
        }
        Ok((limit, offset))
    }
}

/// How many match, per severity.
type Counts = BTreeMap<String, i64>;

/// The matching rows, how many match per severity, and how many of those are
/// of outside services.
async fn find(
    conn: &mut PgConnection,
    caller: &Caller,
    p: &ProblemParams,
    (limit, offset): (i64, i64),
) -> Result<(Vec<Row>, Counts, Counts), ApiError> {
    let (open, severities, sort) = (p.open()?, p.severities()?, p.sort()?);
    if p.hours.is_some_and(|h| !(1..=87_600).contains(&h)) {
        return Err(bad("hours must be 1 to 87600."));
    }
    let scope = folders(&caller.access.scope);
    let hosts = chosen_hosts(conn, p).await?;
    let elsewhere = super::outside::elsewhere(conn).await?;
    let f = Filter {
        elsewhere: &elsewhere,
        outside: p.outside,
        own_first: p.own_first == Some(true),
        scope: scope.as_deref(),
        folder_id: p.folder_id,
        search: p.q.as_deref(),
        open,
        or_needs_fix: p.state.as_deref() == Some("unfinished"),
        severities: severities.as_deref(),
        hosts: hosts.as_deref(),
        service_id: p.service_id,
        acked: p.acked,
        suppressed: p.suppressed,
        in_downtime: p.in_downtime,
        symptoms: p.symptoms,
        hours: p.hours,
        id: None,
    };
    let desc = p.dir == Some(Direction::Desc);
    let rows = problem_list::page(conn, &f, sort, desc, limit, offset)
        .await
        .map_err(ApiError::internal)?;
    let counts = problem_list::counts(conn, &f).await.map_err(ApiError::internal)?;
    let (mut severities, mut outside) = (Counts::new(), Counts::new());
    for (severity, is_outside, n) in counts {
        if is_outside {
            outside.insert(severity.clone(), n);
        }
        *severities.entry(severity).or_default() += n;
    }
    Ok((rows, severities, outside))
}

/// Problems across hosts. Always says how many match in all.
#[utoipa::path(
    get, path = "/api/v2/problems", tag = "problems",
    params(ProblemParams),
    responses(
        (status = 200, description = "One page of problems", body = ProblemPage),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ProblemParams>, QueryRejection>,
) -> Result<Json<ProblemPage>, ApiError> {
    let Query(p) = params.map_err(|e| bad(&e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, severities, outside) = find(&mut conn, &caller, &p, p.limits()?).await?;
    let wanted = p.severities()?;
    let total = severities
        .iter()
        .filter(|(s, _)| wanted.as_ref().is_none_or(|w| w.contains(s)))
        .map(|(_, n)| n)
        .sum();
    Ok(Json(ProblemPage {
        items: rows.into_iter().map(Into::into).collect(),
        total,
        severities,
        outside,
    }))
}

/// All matching problems as a CSV file, not only one page.
#[utoipa::path(
    get, path = "/api/v2/problems.csv", tag = "problems",
    params(ProblemParams),
    responses(
        (status = 200, description = "A CSV file (UTF-8, with a header line)", body = String, content_type = "text/csv"),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn csv(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ProblemParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(p) = params.map_err(|e| bad(&e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, _, _) = find(&mut conn, &caller, &p, (MAX_EXPORT, 0)).await?;
    let mut csv = Csv::new(&[
        "Severity",
        "Host",
        "Service",
        "Trigger",
        "Site",
        "Output",
        "Started",
        "Ended",
        "Seconds",
        "Acknowledged by",
        "Acknowledged",
        "Ticket",
        "Closed because",
    ]);
    for r in &rows {
        csv.row(&[
            &r.severity,
            &r.host,
            &r.service,
            &r.trigger,
            r.site.as_deref().unwrap_or_default(),
            &r.output,
            &r.opened_at,
            r.closed_at.as_deref().unwrap_or_default(),
            &r.seconds.to_string(),
            r.acked_by.as_deref().unwrap_or_default(),
            r.acked_at.as_deref().unwrap_or_default(),
            r.ticket.as_deref().unwrap_or_default(),
            &r.close_note,
        ]);
    }
    Ok(csv.download("problems.csv"))
}

/// One problem in the caller's scope.
/// A problem this person may see.
pub(super) async fn one(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<Row, ApiError> {
    let scope = folders(&caller.access.scope);
    let elsewhere = super::outside::elsewhere(conn).await?;
    let f = Filter {
        elsewhere: &elsewhere,
        scope: scope.as_deref(),
        id: Some(id),
        ..Filter::default()
    };
    problem_list::page(conn, &f, Sort::Severity, false, 1, 0)
        .await
        .map_err(ApiError::internal)?
        .pop()
        .ok_or_else(not_found)
}

/// One problem, open or closed.
#[utoipa::path(
    get, path = "/api/v2/problems/{id}", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses(
        (status = 200, description = "The problem", body = ProblemView),
        (status = 404, description = "No such problem", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ProblemView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    Ok(Json(one(&mut conn, &caller, id).await?.into()))
}

/// The Help article that says what to do about a problem: the service's
/// own, or the one for its host.
#[utoipa::path(
    get, path = "/api/v2/problems/{id}/runbook", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses(
        (status = 200, description = "The article, if there is one", body = ServiceRunbook),
        (status = 404, description = "No such problem", body = super::ErrorBody),
    )
)]
pub async fn runbook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ServiceRunbook>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let p = one(&mut conn, &caller, id).await?;
    crate::help::runbook(&mut conn, p.host_id, p.service_id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// What happened to a problem, oldest first (at most 1,000 entries).
#[utoipa::path(
    get, path = "/api/v2/problems/{id}/events", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses(
        (status = 200, description = "The timeline", body = [ProblemEvent]),
        (status = 404, description = "No such problem", body = super::ErrorBody),
    )
)]
pub async fn events(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<ProblemEvent>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    one(&mut conn, &caller, id).await?;
    let rows = problems::events(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .map(|e| ProblemEvent {
                id: e.id,
                at: e.at,
                kind: e.kind,
                by: e.actor,
                text: e.text,
                detail: e.detail,
            })
            .collect(),
    ))
}

/// The ticket that Sentinel opened for a problem, as the service desk had it
/// a few minutes ago at most, and whether Sentinel could open one.
#[utoipa::path(
    get, path = "/api/v2/problems/{id}/ticket", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses(
        (status = 200, description = "The ticket", body = TicketState),
        (status = 404, description = "No such problem", body = super::ErrorBody),
    )
)]
pub async fn ticket(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<TicketState>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    one(&mut conn, &caller, id).await?;
    let ticket = crate::tickets::of_problem(&mut conn, id).await;
    ticket.map(Json).map_err(ApiError::internal)
}

/// What a problem causes: open problems on hosts that are down or cut off
/// because of it, and hosts that cannot be reached.
#[utoipa::path(
    get, path = "/api/v2/problems/{id}/symptoms", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses(
        (status = 200, description = "Symptoms", body = Symptoms),
        (status = 404, description = "No such problem", body = super::ErrorBody),
    )
)]
pub async fn symptoms(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Symptoms>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    one(&mut conn, &caller, id).await?;
    let scope = folders(&caller.access.scope);
    let problems = host_parents::symptoms(&mut conn, id, scope.as_deref(), 500)
        .await
        .map_err(ApiError::internal)?;
    let hosts = host_parents::unreachable(&mut conn, id, scope.as_deref(), 500)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Symptoms {
        problems: problems
            .into_iter()
            .map(|s| SymptomView {
                id: s.id,
                host: HostRef {
                    id: s.host_id,
                    name: s.host,
                },
                service: s.service,
                trigger: s.trigger,
                severity: s.severity,
            })
            .collect(),
        hosts: hosts.into_iter().map(|(id, name)| HostRef { id, name }).collect(),
    }))
}

/// Does one thing to one or more problems: `acknowledge`,
/// `unacknowledge`, `comment`, `close`, `severity`, `suppress`,
/// `unsuppress` or `ticket`. Problems it does not apply to are skipped, with
/// the reason.
#[utoipa::path(
    post, path = "/api/v2/problems/actions", tag = "problems",
    request_body = ActionRequest,
    responses(
        (status = 200, description = "What was done, and to which", body = ActionResult),
        (status = 403, description = "Needs problems.act on their hosts", body = super::ErrorBody),
        (status = 404, description = "None of them exists", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn act(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ActionRequest>,
) -> Result<Json<ActionResult>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    crate::problems::act(
        &state.store,
        &caller.access,
        &body,
        &caller.actor(),
        &caller.origin(),
        crate::health::now(),
    )
    .await
    .map(Json)
    .map_err(|e| match e {
        ProblemError::NotFound => not_found(),
        ProblemError::Forbidden => ApiError::Forbidden,
        ProblemError::Invalid(fields) => ApiError::Validation(fields),
        ProblemError::Store(e) => ApiError::internal(e),
    })
}

// ---------------------------------------------------------------------------
// Notes on hosts and services

/// A note on a host or a service.
#[derive(Debug, Serialize, ToSchema)]
pub struct CommentView {
    /// Id.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// Who wrote it.
    pub by: String,
    /// The note.
    pub text: String,
    /// You wrote it, so you may remove it.
    pub mine: bool,
}

/// Which notes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CommentParams {
    /// The service's notes; without it, the host's own.
    pub service_id: Option<i64>,
}

/// A new note.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CommentRequest {
    /// The service it is about; leave out for the host.
    #[serde(default)]
    pub service_id: Option<i64>,
    /// The note, 1 to 5,000 characters.
    pub text: String,
}

async fn on_host(
    conn: &mut PgConnection,
    caller: &Caller,
    host: i64,
    service: Option<i64>,
) -> Result<(), ApiError> {
    hosts::get(conn, host, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    if let Some(id) = service {
        services::get(conn, id, false)
            .await
            .map_err(ApiError::internal)?
            .filter(|s| s.host_id == host)
            .ok_or_else(|| ApiError::NotFound("The service was not found.".to_owned()))?;
    }
    Ok(())
}

fn comment_view(c: comments::Comment, caller: &Caller) -> CommentView {
    CommentView {
        id: c.id,
        at: c.at,
        by: c.author,
        text: c.text,
        mine: c.author_id == Some(caller.access.user_id),
    }
}

/// Notes on a host or one of its services, newest first (at most 200).
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/comments", tag = "hosts",
    params(("id" = i64, Path, description = "Host id"), CommentParams),
    responses(
        (status = 200, description = "Notes", body = [CommentView]),
        (status = 404, description = "No such host or service", body = super::ErrorBody),
    )
)]
pub async fn list_comments(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(p): Query<CommentParams>,
) -> Result<Json<Vec<CommentView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    on_host(&mut conn, &caller, id, p.service_id).await?;
    let rows = comments::list(&mut conn, id, p.service_id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(rows.into_iter().map(|c| comment_view(c, &caller)).collect()))
}

/// Leaves a note on a host or one of its services.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/comments", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = CommentRequest,
    responses(
        (status = 201, description = "The note", body = CommentView),
        (status = 403, description = "Needs problems.act on the host", body = super::ErrorBody),
        (status = 404, description = "No such host or service", body = super::ErrorBody),
        (status = 422, description = "The text is missing or too long", body = super::ErrorBody),
    )
)]
pub async fn add_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CommentRequest>,
) -> Result<(StatusCode, Json<CommentView>), ApiError> {
    caller
        .require_on_host(&state.store, Permission::ProblemsAct, id)
        .await?;
    let text = body.text.trim();
    if text.is_empty() || text.chars().count() > 5_000 {
        return Err(ApiError::Validation(BTreeMap::from([(
            "text".to_owned(),
            "Write 1 to 5,000 characters.".to_owned(),
        )])));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    on_host(&mut conn, &caller, id, body.service_id).await?;
    // The person, also when a token of theirs wrote it.
    let author = sentinel_store::audit::Actor {
        id: Some(caller.access.user_id),
        ..caller.actor()
    };
    let new = comments::insert(&mut conn, id, body.service_id, &author, text)
        .await
        .map_err(ApiError::internal)?;
    let c = comments::get(&mut conn, new)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("The comment was not found.".to_owned()))?;
    Ok((StatusCode::CREATED, Json(comment_view(c, &caller))))
}

/// Removes a note: your own, or anyone's if you may edit the host.
#[utoipa::path(
    delete, path = "/api/v2/comments/{id}", tag = "hosts",
    params(("id" = i64, Path, description = "Comment id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 403, description = "Somebody else's", body = super::ErrorBody),
        (status = 404, description = "No such comment", body = super::ErrorBody),
    )
)]
pub async fn remove_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let gone = || ApiError::NotFound("The comment was not found.".to_owned());
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let c = comments::get(&mut conn, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(gone)?;
    on_host(&mut conn, &caller, c.host_id, None)
        .await
        .map_err(|_| gone())?;
    drop(conn);
    let needed = if c.author_id == Some(caller.access.user_id) {
        Permission::ProblemsAct
    } else {
        Permission::InventoryEdit
    };
    caller.require_on_host(&state.store, needed, c.host_id).await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    comments::delete(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
