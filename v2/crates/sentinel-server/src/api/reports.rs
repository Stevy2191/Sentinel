//! Reports (phase 5, H): `/api/v2/reports` and `/api/v2/report-setups`.
//! Reading needs to see everything that a report is about; changing needs
//! "Make reports" too. Developer notes: `v2/docs/dev/reports.md`.

use std::collections::BTreeMap;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sentinel_report::Document;
use sentinel_store::reports as store;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::accounts::preferences::given;
use crate::reports::setup::{Format, Look, Part, Setup};
use crate::reports::{self, By, Choice, Edit, FollowUpEdit, Line, Open, Outgoing, ReportError, Rows, Saved};

/// A connection from the pool.
type PoolConnection = sqlx::pool::PoolConnection<sqlx::Postgres>;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    let logo = put(set_logo)
        .get(logo)
        .delete(remove_logo)
        // Base64 takes a third more.
        .layer(DefaultBodyLimit::max(reports::MAX_LOGO / 3 * 4 + 1_024));
    Router::new()
        .route("/reports", get(list).post(create))
        .route("/reports/look", get(look))
        .route("/reports/people", get(people))
        .route("/reports/logo", logo)
        .route("/reports/logo/version", get(logo_version))
        .route("/reports/follow-ups", get(follow_ups))
        .route(
            "/reports/follow-ups/{id}",
            patch(change_follow_up).delete(remove_follow_up),
        )
        .route("/reports/{id}", get(read).patch(change).delete(remove))
        .route("/reports/{id}/final", post(make_final))
        .route("/reports/{id}/reopen", post(reopen))
        .route("/reports/{id}/layout", post(layout))
        .route("/reports/{id}/email", post(email))
        .route("/reports/{id}/file", get(file))
        .route("/reports/{id}/follow-ups", post(add_follow_up))
        .route("/report-setups", get(setups).post(add_setup))
        .route("/report-setups/preview", post(preview))
        .route(
            "/report-setups/{id}",
            get(setup).put(change_setup).delete(remove_setup),
        )
        .route("/report-setups/{id}/make", post(make))
        .route("/problems/{id}/cause", get(cause).put(set_cause))
}

fn error(e: ReportError) -> ApiError {
    match e {
        ReportError::NotFound => ApiError::NotFound(e.to_string()),
        ReportError::Invalid(fields) => ApiError::Validation(fields),
        ReportError::NotNow(why) => ApiError::Conflict(why),
        e => ApiError::internal(e),
    }
}

async fn connection(state: &AppState) -> Result<PoolConnection, ApiError> {
    state.store.pool().acquire().await.map_err(ApiError::internal)
}

fn time(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_string()
}

/// Who asks, for what they change.
struct Who {
    name: String,
    actor: sentinel_store::audit::Actor,
    origin: sentinel_store::audit::Origin,
}

impl Who {
    /// Refuses without "Make reports".
    fn of(caller: &Caller) -> Result<Self, ApiError> {
        caller.require(Permission::ReportsManage)?;
        Ok(Self {
            name: if caller.user.display_name.is_empty() {
                caller.user.username.clone()
            } else {
                caller.user.display_name.clone()
            },
            actor: caller.actor(),
            origin: caller.origin(),
        })
    }

    fn by<'a>(&'a self, caller: &'a Caller) -> By<'a> {
        By {
            user_id: Some(caller.access.user_id),
            name: &self.name,
            actor: &self.actor,
            origin: &self.origin,
            scope: &caller.access.scope,
        }
    }
}

/// A report in the list.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportRow {
    /// Id.
    pub id: i64,
    /// `incident` or `period`.
    pub kind: String,
    /// Title.
    pub title: String,
    /// The days it covers, or when the incident began.
    pub covers: String,
    /// `draft` or `final`.
    pub status: &'static str,
    /// Its version: 1, and one more for every correction.
    pub version: i32,
    /// When it was made.
    pub made_at: String,
    /// By whom; `null`: on its schedule.
    pub made_by: Option<String>,
    /// When it became final.
    pub final_at: Option<String>,
    /// When it last went out.
    pub sent_at: Option<String>,
}

impl From<store::Report> for ReportRow {
    fn from(r: store::Report) -> Self {
        Self {
            id: r.id,
            kind: r.kind,
            title: r.title,
            covers: r.covers,
            status: if r.draft { "draft" } else { "final" },
            version: r.version,
            made_at: time(r.made_at),
            made_by: r.made_by,
            final_at: r.final_at.map(time),
            sent_at: r.sent_at.map(time),
        }
    }
}

/// Something with a name.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportRef {
    /// Id.
    pub id: i64,
    /// Title.
    pub title: String,
}

/// What is still to do after an incident.
#[derive(Debug, Serialize, ToSchema)]
pub struct FollowUpView {
    /// Id.
    pub id: i64,
    /// Its report, while that exists.
    pub report: Option<ReportRef>,
    /// What.
    pub text: String,
    /// Who.
    pub owner: String,
    /// The day it is due, `YYYY-MM-DD`.
    pub due: Option<String>,
    /// Ticket.
    pub ticket: String,
    /// When it was done.
    pub done_at: Option<String>,
}

impl From<store::FollowUp> for FollowUpView {
    fn from(f: store::FollowUp) -> Self {
        Self {
            id: f.id,
            report: f
                .report_id
                .zip(f.report)
                .map(|(id, title)| ReportRef { id, title }),
            text: f.text,
            owner: f.owner,
            due: f.due,
            ticket: f.ticket,
            done_at: f.done_at.map(time),
        }
    }
}

/// An earlier version of a report.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportVersion {
    /// Its number.
    pub version: i32,
    /// When it was final.
    pub final_at: String,
}

/// A report with everything its page shows.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportView {
    /// As in the list.
    #[serde(flatten)]
    pub row: ReportRow,
    /// On paper.
    pub paper: Document,
    /// Its parts.
    pub parts: Vec<Part>,
    /// What people wrote, by part.
    pub words: BTreeMap<String, String>,
    /// What a person says it came from.
    pub cause: Option<String>,
    /// The problems it is made from.
    pub problems: Vec<ReportRef>,
    /// What its timeline can have.
    pub entries: Vec<Line>,
    /// The rows of its parts that can be changed or left out, by part.
    pub rows: Rows,
    /// What its chart can show.
    pub values: Vec<Choice>,
    /// Its follow-ups.
    pub follow_ups: Vec<FollowUpView>,
    /// Earlier versions, the newest first.
    pub versions: Vec<ReportVersion>,
    /// It goes out to the people of its schedule once it is final.
    pub send_after: bool,
    /// Whether you may change it.
    pub can_change: bool,
}

fn view(caller: &Caller, o: Open) -> ReportView {
    ReportView {
        send_after: o.report.send_after && o.report.draft && o.report.version == 1,
        row: o.report.into(),
        paper: o.paper,
        parts: o.parts,
        words: o.words,
        cause: o.cause,
        problems: o
            .problems
            .into_iter()
            .map(|(id, title)| ReportRef { id, title })
            .collect(),
        entries: o.entries,
        rows: o.rows,
        values: o.values,
        follow_ups: o.follow_ups.into_iter().map(FollowUpView::from).collect(),
        versions: o
            .versions
            .into_iter()
            .map(|(version, at)| ReportVersion {
                version,
                final_at: time(at),
            })
            .collect(),
        can_change: caller.access.can(Permission::ReportsManage),
    }
}

async fn show(state: &AppState, caller: &Caller, id: i64) -> Result<Json<ReportView>, ApiError> {
    let mut conn = connection(state).await?;
    let open = reports::open(&mut conn, &caller.access.scope, id).await;
    Ok(Json(view(caller, open.map_err(error)?)))
}

/// The reports about what you see, the newest first.
#[utoipa::path(get, path = "/api/v2/reports", tag = "reports", responses((status = 200, body = [ReportRow])))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<ReportRow>>, ApiError> {
    let mut conn = connection(&state).await?;
    let all = reports::list(&mut conn, &caller.access.scope)
        .await
        .map_err(error)?;
    Ok(Json(all.into_iter().map(ReportRow::from).collect()))
}

/// What an incident report is about.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportRequest {
    /// 1 to 50 problems that make up the incident.
    pub problems: Vec<i64>,
}

/// What was made.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportMade {
    /// The report's id.
    pub id: i64,
}

/// Makes a report about an incident. It begins as a draft.
#[utoipa::path(post, path = "/api/v2/reports", tag = "reports", request_body = ReportRequest,
    responses((status = 201, body = ReportMade), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ReportRequest>,
) -> Result<(StatusCode, Json<ReportMade>), ApiError> {
    let who = Who::of(&caller)?;
    let id = reports::make_incident(&state.store, &body.problems, &who.by(&caller)).await;
    Ok((
        StatusCode::CREATED,
        Json(ReportMade {
            id: id.map_err(error)?,
        }),
    ))
}

/// One report. A draft has the facts of this moment.
#[utoipa::path(get, path = "/api/v2/reports/{id}", tag = "reports",
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 200, body = ReportView), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ReportView>, ApiError> {
    show(&state, &caller, id).await
}

/// A change to a draft; what is left out stays.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ReportChange {
    /// Title.
    pub title: Option<String>,
    /// All of its parts, in order.
    pub parts: Option<Vec<Part>>,
    /// Words by part, or by `part/row/column` for one place in its table or
    /// figures (the small line there: `part/row/columnn`; the words below a
    /// chart: `part/label/0`); `/subtitle` and `/by` stand at the top. `null`
    /// goes back to the words that Sentinel writes.
    pub words: BTreeMap<String, Option<String>>,
    /// What it came from: `provider`, `power`, `cable`, `equipment`,
    /// `software`, `change`, `capacity`, `security`, `outside` or `other`;
    /// `null`: not known.
    #[serde(deserialize_with = "given")]
    #[schema(value_type = Option<String>)]
    pub cause: Option<Option<String>>,
}

/// Changes a draft.
#[utoipa::path(patch, path = "/api/v2/reports/{id}", tag = "reports", request_body = ReportChange,
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 200, body = ReportView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, description = "It is final", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn change(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<ReportChange>,
) -> Result<Json<ReportView>, ApiError> {
    let who = Who::of(&caller)?;
    let edit = Edit {
        title: b.title,
        parts: b.parts,
        words: b.words,
        cause: b.cause,
    };
    reports::edit(&state.store, id, edit, &who.by(&caller))
        .await
        .map_err(error)?;
    show(&state, &caller, id).await
}

/// Deletes a report with its versions; its follow-ups stay.
#[utoipa::path(delete, path = "/api/v2/reports/{id}", tag = "reports",
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let who = Who::of(&caller)?;
    let done = reports::delete(&state.store, id, &who.by(&caller)).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// Keeps a report as it is now. One that waited for this goes out.
#[utoipa::path(post, path = "/api/v2/reports/{id}/final", tag = "reports",
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 200, body = ReportView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn make_final(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ReportView>, ApiError> {
    let who = Who::of(&caller)?;
    // It may go out to addresses outside with this.
    caller.require_person()?;
    reports::make_final(&state.store, id, &who.by(&caller))
        .await
        .map_err(error)?;
    show(&state, &caller, id).await
}

/// Makes a final report a draft again, as its next version. The old one is
/// kept.
#[utoipa::path(post, path = "/api/v2/reports/{id}/reopen", tag = "reports",
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 200, body = ReportView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn reopen(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ReportView>, ApiError> {
    let who = Who::of(&caller)?;
    reports::reopen(&state.store, id, &who.by(&caller))
        .await
        .map_err(error)?;
    show(&state, &caller, id).await
}

/// New reports about incidents begin with the parts of this one.
#[utoipa::path(post, path = "/api/v2/reports/{id}/layout", tag = "reports",
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 204, description = "Done"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn layout(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let who = Who::of(&caller)?;
    let done = reports::use_layout(&state.store, id, &who.by(&caller)).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// To whom a report goes.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ReportEmail {
    /// Accounts; those who may not see the report get none.
    pub users: Vec<i64>,
    /// Other addresses.
    pub emails: Vec<String>,
    /// A few words with it, up to 2,000 characters.
    pub note: String,
    /// Attached as.
    pub formats: Vec<Format>,
}

/// Sends a report by email.
#[utoipa::path(post, path = "/api/v2/reports/{id}/email", tag = "reports", request_body = ReportEmail,
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 204, description = "Sent"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "Not sent, and why", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn email(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<ReportEmail>,
) -> Result<StatusCode, ApiError> {
    let who = Who::of(&caller)?;
    caller.require_person()?;
    let out = Outgoing {
        users: b.users,
        emails: b.emails,
        note: b.note,
        formats: b.formats,
    };
    let mailer = crate::mail::Mailer::default();
    let by = who.by(&caller);
    let done = reports::deliver(&state.store, &state.settings, &mailer, id, out, &by).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// Which file.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReportFile {
    /// `pdf` or `docx`.
    #[serde(rename = "as")]
    pub kind: Format,
    /// An earlier version.
    pub version: Option<i32>,
}

/// A report as PDF or Word.
#[utoipa::path(get, path = "/api/v2/reports/{id}/file", tag = "reports",
    params(("id" = i64, Path, description = "Report id"), ReportFile),
    responses((status = 200, description = "The file"), (status = 404, body = super::ErrorBody)))]
pub async fn file(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    query: Result<Query<ReportFile>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(q) = query.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut conn = connection(&state).await?;
    let open = reports::open(&mut conn, &caller.access.scope, id)
        .await
        .map_err(error)?;
    let f = reports::file(&mut conn, &open, q.version, q.kind)
        .await
        .map_err(error)?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(f.format.media_type()),
    );
    // Letters of every alphabet, for the programs that know this.
    let coded: String = f
        .name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let plain: String = f
        .name
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let name = format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{coded}");
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&name).map_err(ApiError::internal)?,
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((headers, f.bytes).into_response())
}

// Follow-ups.

/// The follow-ups of the reports you see, open ones first.
#[utoipa::path(get, path = "/api/v2/reports/follow-ups", tag = "reports",
    responses((status = 200, body = [FollowUpView])))]
pub async fn follow_ups(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<FollowUpView>>, ApiError> {
    let mut conn = connection(&state).await?;
    let all = reports::follow_ups(&mut conn, &caller.access.scope).await;
    Ok(Json(
        all.map_err(error)?.into_iter().map(FollowUpView::from).collect(),
    ))
}

/// A follow-up; what is left out stays.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FollowUpRequest {
    /// What, up to 500 characters.
    pub text: Option<String>,
    /// Who.
    pub owner: Option<String>,
    /// The day it is due, `YYYY-MM-DD`; `null`: none.
    #[serde(deserialize_with = "given")]
    #[schema(value_type = Option<String>)]
    pub due: Option<Option<String>>,
    /// Ticket.
    pub ticket: Option<String>,
    /// Whether it is done.
    pub done: Option<bool>,
}

impl From<FollowUpRequest> for FollowUpEdit {
    fn from(r: FollowUpRequest) -> Self {
        Self {
            text: r.text,
            owner: r.owner,
            due: r.due,
            ticket: r.ticket,
            done: r.done,
        }
    }
}

/// Adds a follow-up to a report, also to a final one.
#[utoipa::path(post, path = "/api/v2/reports/{id}/follow-ups", tag = "reports", request_body = FollowUpRequest,
    params(("id" = i64, Path, description = "Report id")),
    responses((status = 201, body = FollowUpView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn add_follow_up(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<FollowUpRequest>,
) -> Result<(StatusCode, Json<FollowUpView>), ApiError> {
    let who = Who::of(&caller)?;
    let made = reports::save_follow_up(&state.store, Some(id), None, b.into(), &who.by(&caller)).await;
    Ok((StatusCode::CREATED, Json(made.map_err(error)?.into())))
}

/// Changes a follow-up.
#[utoipa::path(patch, path = "/api/v2/reports/follow-ups/{id}", tag = "reports", request_body = FollowUpRequest,
    params(("id" = i64, Path, description = "Follow-up id")),
    responses((status = 200, body = FollowUpView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn change_follow_up(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<FollowUpRequest>,
) -> Result<Json<FollowUpView>, ApiError> {
    let who = Who::of(&caller)?;
    let changed = reports::save_follow_up(&state.store, None, Some(id), b.into(), &who.by(&caller)).await;
    Ok(Json(changed.map_err(error)?.into()))
}

/// Deletes a follow-up.
#[utoipa::path(delete, path = "/api/v2/reports/follow-ups/{id}", tag = "reports",
    params(("id" = i64, Path, description = "Follow-up id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove_follow_up(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let who = Who::of(&caller)?;
    let done = reports::delete_follow_up(&state.store, id, &who.by(&caller)).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

// Look, people and logo.

/// A person who can get a report.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportPerson {
    /// Account id.
    pub id: i64,
    /// Name.
    pub name: String,
}

/// Who can get a report by email: accounts with an address.
#[utoipa::path(get, path = "/api/v2/reports/people", tag = "reports",
    responses((status = 200, body = [ReportPerson]), (status = 403, body = super::ErrorBody)))]
pub async fn people(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<ReportPerson>>, ApiError> {
    caller.require(Permission::ReportsManage)?;
    let mut conn = connection(&state).await?;
    let all = store::reachable(&mut conn).await.map_err(ApiError::internal)?;
    Ok(Json(
        all.into_iter()
            .map(|(id, name)| ReportPerson { id, name })
            .collect(),
    ))
}

/// The look that new reports begin with.
#[utoipa::path(get, path = "/api/v2/reports/look", tag = "reports", responses((status = 200, body = Look)))]
pub async fn look(State(state): State<AppState>, _caller: Caller) -> Result<Json<Look>, ApiError> {
    let mut conn = connection(&state).await?;
    reports::look(&mut conn).await.map(Json).map_err(error)
}

/// Which logo there is.
#[derive(Debug, Serialize, ToSchema)]
pub struct LogoVersion {
    /// Changes with the picture; `null`: none.
    pub version: Option<String>,
}

/// Whether there is a logo, and when to load it again.
#[utoipa::path(get, path = "/api/v2/reports/logo/version", tag = "reports",
    responses((status = 200, body = LogoVersion)))]
pub async fn logo_version(
    State(state): State<AppState>,
    _caller: Caller,
) -> Result<Json<LogoVersion>, ApiError> {
    let mut conn = connection(&state).await?;
    let version = store::logo_version(&mut conn).await.map_err(ApiError::internal)?;
    Ok(Json(LogoVersion { version }))
}

/// The organization's logo.
#[utoipa::path(get, path = "/api/v2/reports/logo", tag = "reports",
    responses((status = 200, description = "PNG or JPEG"), (status = 404, body = super::ErrorBody)))]
pub async fn logo(State(state): State<AppState>, _caller: Caller) -> Result<Response, ApiError> {
    let mut conn = connection(&state).await?;
    let (bytes, kind) = store::logo(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("There is no logo.".to_owned()))?;
    let kind = if kind == "png" { "image/png" } else { "image/jpeg" };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, max-age=86400"),
    ];
    Ok((headers, bytes).into_response())
}

/// A new logo.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LogoRequest {
    /// PNG or JPEG as base64, at most 500 KB.
    pub data: String,
}

async fn replace_logo(
    state: &AppState,
    caller: &Caller,
    bytes: Option<&[u8]>,
) -> Result<StatusCode, ApiError> {
    // It is on everyone's reports.
    caller.require_everywhere(Permission::SettingsManage)?;
    let who = Who::of(caller)?;
    let done = reports::set_logo(&state.store, bytes, &who.by(caller)).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// Replaces the logo on all reports.
#[utoipa::path(put, path = "/api/v2/reports/logo", tag = "reports", request_body = LogoRequest,
    responses((status = 204, description = "Saved"), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn set_logo(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(b): ApiJson<LogoRequest>,
) -> Result<StatusCode, ApiError> {
    let bytes = STANDARD
        .decode(b.data.as_bytes())
        .map_err(|_| field_error("data", "Choose a PNG or JPEG picture."))?;
    replace_logo(&state, &caller, Some(&bytes)).await
}

/// Takes the logo away.
#[utoipa::path(delete, path = "/api/v2/reports/logo", tag = "reports",
    responses((status = 204, description = "Gone"), (status = 403, body = super::ErrorBody)))]
pub async fn remove_logo(State(state): State<AppState>, caller: Caller) -> Result<StatusCode, ApiError> {
    replace_logo(&state, &caller, None).await
}

// Saved reports.

/// A saved report with its schedule.
#[derive(Debug, Serialize, ToSchema)]
pub struct SavedReportView {
    /// Id.
    pub id: i64,
    /// What people set.
    #[serde(flatten)]
    pub setup: Setup,
    /// When it is made next.
    pub next_at: Option<String>,
    /// When it was last made on its schedule.
    pub last_at: Option<String>,
    /// The last report made from it.
    pub last_report: Option<i64>,
    /// Whom it goes to, in words.
    pub goes_to: Vec<String>,
    /// What it covers, in words.
    pub about: String,
    /// What went wrong the last time.
    pub problem: Option<String>,
}

fn saved(names: &BTreeMap<i64, String>, s: Saved) -> SavedReportView {
    SavedReportView {
        id: s.row.id,
        next_at: s.row.next_at.map(time),
        last_at: s.row.last_at.map(time),
        last_report: s.row.last_report,
        goes_to: s
            .setup
            .users
            .iter()
            .filter_map(|id| names.get(id))
            .chain(&s.setup.emails)
            .cloned()
            .collect(),
        about: s.about,
        problem: s.row.last_error.or(s.row.mail_error),
        setup: s.setup,
    }
}

async fn all_saved(conn: &mut PoolConnection, all: Vec<Saved>) -> Result<Vec<SavedReportView>, ApiError> {
    let ids: Vec<i64> = all.iter().flat_map(|s| s.setup.users.iter().copied()).collect();
    let names = store::people(conn, &ids).await.map_err(ApiError::internal)?;
    let names = names.into_iter().collect();
    Ok(all.into_iter().map(|s| saved(&names, s)).collect())
}

async fn one_saved(state: &AppState, s: Saved) -> Result<Json<SavedReportView>, ApiError> {
    let mut conn = connection(state).await?;
    let one = all_saved(&mut conn, vec![s]).await?.pop();
    one.map(Json).ok_or_else(|| error(ReportError::NotFound))
}

/// Saved reports about what you see, by name.
#[utoipa::path(get, path = "/api/v2/report-setups", tag = "reports",
    responses((status = 200, body = [SavedReportView])))]
pub async fn setups(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<SavedReportView>>, ApiError> {
    let mut conn = connection(&state).await?;
    let all = reports::setups(&mut conn, &caller.access.scope)
        .await
        .map_err(error)?;
    all_saved(&mut conn, all).await.map(Json)
}

/// One saved report.
#[utoipa::path(get, path = "/api/v2/report-setups/{id}", tag = "reports",
    params(("id" = i64, Path, description = "Saved report id")),
    responses((status = 200, body = SavedReportView), (status = 404, body = super::ErrorBody)))]
pub async fn setup(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<SavedReportView>, ApiError> {
    let mut conn = connection(&state).await?;
    let one = reports::setup_of(&mut conn, &caller.access.scope, id).await;
    drop(conn);
    one_saved(&state, one.map_err(error)?).await
}

async fn save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    b: Setup,
) -> Result<Json<SavedReportView>, ApiError> {
    let who = Who::of(caller)?;
    // It says to whom reports go, also outside.
    caller.require_person()?;
    let s = reports::save_setup(&state.store, id, b, &who.by(caller)).await;
    one_saved(state, s.map_err(error)?).await
}

/// Saves a report, with a schedule or without.
#[utoipa::path(post, path = "/api/v2/report-setups", tag = "reports", request_body = Setup,
    responses((status = 201, body = SavedReportView), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn add_setup(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(b): ApiJson<Setup>,
) -> Result<(StatusCode, Json<SavedReportView>), ApiError> {
    Ok((StatusCode::CREATED, save(&state, &caller, None, b).await?))
}

/// Changes a saved report. What was made from it stays as it is.
#[utoipa::path(put, path = "/api/v2/report-setups/{id}", tag = "reports", request_body = Setup,
    params(("id" = i64, Path, description = "Saved report id")),
    responses((status = 200, body = SavedReportView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn change_setup(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<Setup>,
) -> Result<Json<SavedReportView>, ApiError> {
    save(&state, &caller, Some(id), b).await
}

/// Deletes a saved report and its schedule; what was made from it stays.
#[utoipa::path(delete, path = "/api/v2/report-setups/{id}", tag = "reports",
    params(("id" = i64, Path, description = "Saved report id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove_setup(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let who = Who::of(&caller)?;
    let done = reports::delete_setup(&state.store, id, &who.by(&caller)).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}

/// Makes a report from a saved one now, as a draft.
#[utoipa::path(post, path = "/api/v2/report-setups/{id}/make", tag = "reports",
    params(("id" = i64, Path, description = "Saved report id")),
    responses((status = 201, body = ReportMade), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn make(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<ReportMade>), ApiError> {
    let who = Who::of(&caller)?;
    let id = reports::make_now(&state.store, id, &who.by(&caller)).await;
    Ok((
        StatusCode::CREATED,
        Json(ReportMade {
            id: id.map_err(error)?,
        }),
    ))
}

/// How a report would look if it were made now. Saves nothing.
#[utoipa::path(post, path = "/api/v2/report-setups/preview", tag = "reports", request_body = Setup,
    responses((status = 200, body = Document), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(b): ApiJson<Setup>,
) -> Result<Json<Document>, ApiError> {
    let who = Who::of(&caller)?;
    let mut conn = connection(&state).await?;
    let paper = reports::preview(&mut conn, b, &who.by(&caller)).await;
    paper.map(Json).map_err(error)
}

// The cause of a problem.

/// What a problem came from, as people say.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProblemCause {
    /// `provider`, `power`, `cable`, `equipment`, `software`, `change`,
    /// `capacity`, `security`, `outside` or `other`; `null`: not known.
    pub cause: Option<String>,
}

/// What a problem came from.
#[utoipa::path(get, path = "/api/v2/problems/{id}/cause", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses((status = 200, body = ProblemCause), (status = 404, body = super::ErrorBody)))]
pub async fn cause(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ProblemCause>, ApiError> {
    let mut conn = connection(&state).await?;
    super::problems::one(&mut conn, &caller, id).await?;
    let cause = store::cause(&mut conn, id).await.map_err(ApiError::internal)?;
    Ok(Json(ProblemCause { cause }))
}

/// Says what a problem came from, for reports.
#[utoipa::path(put, path = "/api/v2/problems/{id}/cause", tag = "problems", request_body = ProblemCause,
    params(("id" = i64, Path, description = "Problem id")),
    responses((status = 204, description = "Saved"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn set_cause(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(b): ApiJson<ProblemCause>,
) -> Result<StatusCode, ApiError> {
    let mut conn = connection(&state).await?;
    let p = super::problems::one(&mut conn, &caller, id).await?;
    drop(conn);
    caller
        .require_on_host(&state.store, Permission::ProblemsAct, p.host_id)
        .await?;
    let who = (caller.actor(), caller.origin());
    let done = reports::set_cause(&state.store, id, b.cause.as_deref(), &who.0, &who.1).await;
    done.map(|()| StatusCode::NO_CONTENT).map_err(error)
}
