//! `/api/v2/auth/microsoft`: Sign in with Microsoft, and which Entra groups
//! give what (administrators).
//!
//! A trip starts with `POST .../sign-in`, `.../confirm` or `.../test`,
//! which answers with the address to go to and sets a cookie for the way
//! back. Microsoft returns people to the web app's `/sign-in/microsoft`
//! page, which posts what it got to `.../finish`. That way every cookie can
//! stay `SameSite=Strict`. Developer notes:
//! `v2/docs/dev/microsoft-sign-in.md`.

use axum::extract::{Path, State};
use axum::http::header::{COOKIE, SET_COOKIE, USER_AGENT};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_store::microsoft::Group;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{
    self, Caller, NextStep, SecondSteps, Stage, UserView, field_error, limited_sign_in, load_session,
    start_session,
};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::accounts::PasswordSignIn;
use crate::microsoft::groups::{Admitted, GroupInput};
use crate::microsoft::{MicrosoftError, Person, Purpose, Trip, WAIT_SECONDS};
use crate::roles::{AccessInput, RoleError};

const COOKIE_SECURE: &str = "__Host-sentinel_microsoft";
const COOKIE_PLAIN: &str = "sentinel_microsoft";

/// The `/api/v2/auth` routes for Microsoft.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/options", get(options))
        .route("/microsoft", get(setup))
        .route("/microsoft/sign-in", post(sign_in))
        .route("/microsoft/test", post(test))
        .route("/microsoft/finish", post(finish))
        .route("/microsoft/groups", get(groups).post(add_group))
        .route("/microsoft/groups/{id}", put(change_group).delete(remove_group))
}

/// What the sign-in page needs to know before anyone signs in.
#[derive(Debug, Serialize, ToSchema)]
pub struct SignInOptions {
    /// Sign in with Microsoft is set up and on.
    pub microsoft: bool,
    /// The eye on the sign-in page is alive (`look.eye`).
    pub eye: bool,
}

/// What an administrator needs to set it up.
#[derive(Debug, Serialize, ToSchema)]
pub struct MicrosoftSetup {
    /// The redirect URI to enter at Microsoft; `null` while Sentinel's own
    /// address (`general.external_url`) is not set.
    pub redirect_uri: Option<String>,
    /// Everything is set and it is on.
    pub on: bool,
}

/// Where to send the browser.
#[derive(Debug, Serialize, ToSchema)]
pub struct TripView {
    /// An address at Microsoft.
    pub url: String,
}

/// What Microsoft put in the address on the way back.
#[derive(Debug, Deserialize, ToSchema)]
pub struct FinishRequest {
    /// `state`.
    pub state: String,
    /// `code`, when it worked.
    pub code: Option<String>,
    /// `error`, when it did not.
    pub error: Option<String>,
    /// `error_description`.
    pub error_description: Option<String>,
}

/// How a trip ended.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum FinishView {
    /// Signed in; a session cookie is set.
    SignedIn {
        /// The user.
        user: UserView,
    },
    /// Microsoft did not ask for a second step, so Sentinel's own comes
    /// next, as after a password.
    SecondStep {
        /// The user.
        user: UserView,
        /// What to do next.
        next: NextStep,
        /// What the account can use.
        second_steps: SecondSteps,
    },
    /// What a test found.
    Test(MicrosoftTest),
}

/// What Microsoft said about the administrator who tried it.
#[derive(Debug, Serialize, ToSchema)]
pub struct MicrosoftTest {
    /// Sign-in name.
    pub username: String,
    /// Name.
    pub name: String,
    /// Email.
    pub email: Option<String>,
    /// Object ids of their groups.
    pub groups: Vec<String>,
    /// They are in more groups than Microsoft lists.
    pub too_many_groups: bool,
    /// Names of the groups in Sentinel they are in: what lets them in.
    pub matched: Vec<String>,
    /// Microsoft said it asked for a second step (the `amr` claim).
    pub second_step: bool,
    /// Microsoft said who they are in Active Directory (the `onprem_sid`
    /// claim). `null` while Sentinel does not use Active Directory.
    pub windows_known: Option<bool>,
}

/// A group in Entra and what its members get.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MicrosoftGroupView {
    /// Id.
    pub id: i64,
    /// Its object id in Entra.
    pub object_id: String,
    /// Name.
    pub name: String,
    /// Roles its members get.
    pub role_ids: Vec<i64>,
    /// Folders and sites they are limited to; empty: everywhere.
    pub scope: Vec<i64>,
}

/// A group to add or change.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MicrosoftGroupRequest {
    /// Its object id in Entra; that of one person works too.
    pub object_id: String,
    /// What people call it.
    pub name: String,
    /// Role ids (at least one).
    pub role_ids: Vec<i64>,
    /// Folder or site ids; empty: everywhere.
    #[serde(default)]
    pub scope: Vec<i64>,
}

impl From<Group> for MicrosoftGroupView {
    fn from(g: Group) -> Self {
        Self {
            id: g.id,
            object_id: g.object_id,
            name: g.name,
            role_ids: g.roles,
            scope: g.scope,
        }
    }
}

impl From<MicrosoftGroupRequest> for GroupInput {
    fn from(r: MicrosoftGroupRequest) -> Self {
        Self {
            object_id: r.object_id,
            name: r.name,
            access: AccessInput {
                role_ids: r.role_ids,
                scope: r.scope,
            },
        }
    }
}

/// For everyone: what is wrong with the settings is only logged.
fn for_everyone(e: MicrosoftError) -> ApiError {
    match e {
        MicrosoftError::NotSetUp(_) => ApiError::NotFound("Sign in with Microsoft is not set up.".to_owned()),
        MicrosoftError::Expired | MicrosoftError::NoAccess(_) | MicrosoftError::NameTaken(_) => {
            ApiError::SignInRefused(e.to_string())
        }
        MicrosoftError::Refused(why) => {
            tracing::warn!(%why, "sign in with Microsoft failed");
            ApiError::SignInRefused(
                "Signing in with Microsoft did not work. An administrator can see why with Test \
                 sign-in in Admin > Authentication."
                    .to_owned(),
            )
        }
        MicrosoftError::Unreachable(why) => {
            tracing::warn!(%why, "sign in with Microsoft failed");
            ApiError::Unavailable("Microsoft cannot be reached right now. Try again in a while.".to_owned())
        }
        e => ApiError::internal(e),
    }
}

/// For an administrator who tries it.
fn for_admins(e: MicrosoftError) -> ApiError {
    match e {
        MicrosoftError::Store(_) | MicrosoftError::Settings(_) | MicrosoftError::Internal(_) => {
            ApiError::internal(e)
        }
        e => ApiError::Conflict(e.to_string()),
    }
}

fn group_error(e: RoleError) -> ApiError {
    match e {
        RoleError::Invalid(field, why) => field_error(field, &why),
        RoleError::NotFound(_) => ApiError::NotFound(e.to_string()),
        e => ApiError::internal(e),
    }
}

fn cookie(https: bool, value: &str, max_age: i64) -> Result<HeaderValue, ApiError> {
    let (name, secure) = if https {
        (COOKIE_SECURE, "; Secure")
    } else {
        (COOKIE_PLAIN, "")
    };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .map_err(ApiError::internal)
}

/// Over HTTPS only the `__Host-` name counts, as for the session.
fn cookie_value(headers: &HeaderMap, https: bool) -> Option<String> {
    let wanted = if https { COOKIE_SECURE } else { COOKIE_PLAIN };
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == wanted)
        .map(|(_, value)| value.to_owned())
}

fn leave(client: &ClientInfo, trip: Trip) -> Result<Response, ApiError> {
    let set = cookie(client.https, &trip.cookie, WAIT_SECONDS)?;
    let mut res = Json(TripView { url: trip.url }).into_response();
    res.headers_mut().append(SET_COOKIE, set);
    Ok(res)
}

fn require_admin(caller: &Caller) -> Result<(), ApiError> {
    if caller.access.admin {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// Which ways to sign in the sign-in page shows, and whether its eye moves.
#[utoipa::path(get, path = "/api/v2/auth/options", tag = "auth",
    responses((status = 200, body = SignInOptions)))]
pub async fn options(State(state): State<AppState>) -> Result<Json<SignInOptions>, ApiError> {
    let microsoft = state.accounts.microsoft().is_on().await.map_err(for_everyone)?;
    Ok(Json(SignInOptions {
        microsoft,
        eye: auth::setting(&state, "look.eye").await?,
    }))
}

/// What to enter at Microsoft (administrators). The rest are settings,
/// `microsoft.*`.
#[utoipa::path(get, path = "/api/v2/auth/microsoft", tag = "auth",
    responses((status = 200, body = MicrosoftSetup), (status = 403, body = super::ErrorBody)))]
pub async fn setup(State(state): State<AppState>, caller: Caller) -> Result<Json<MicrosoftSetup>, ApiError> {
    require_admin(&caller)?;
    let m = state.accounts.microsoft();
    Ok(Json(MicrosoftSetup {
        redirect_uri: m.return_address().await.map_err(for_admins)?,
        on: m.is_on().await.map_err(for_admins)?,
    }))
}

/// Starts signing in with Microsoft: send the browser to `url`.
#[utoipa::path(post, path = "/api/v2/auth/microsoft/sign-in", tag = "auth",
    responses((status = 200, body = TripView),
              (status = 404, description = "Not set up", body = super::ErrorBody)))]
pub async fn sign_in(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
) -> Result<Response, ApiError> {
    let trip = state.accounts.microsoft().begin(Purpose::SignIn).await;
    leave(&client, trip.map_err(for_everyone)?)
}

/// Starts a test of the saved settings (administrators). Nobody is signed
/// in by it.
#[utoipa::path(post, path = "/api/v2/auth/microsoft/test", tag = "auth",
    responses((status = 200, body = TripView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Something is not set, and what", body = super::ErrorBody)))]
pub async fn test(State(state): State<AppState>, caller: Caller) -> Result<Response, ApiError> {
    require_admin(&caller)?;
    let trip = state.accounts.microsoft().begin(Purpose::Test).await;
    leave(&caller.client, trip.map_err(for_admins)?)
}

/// Ends a trip with what Microsoft put in the address on the way back.
#[utoipa::path(post, path = "/api/v2/auth/microsoft/finish", tag = "auth", request_body = FinishRequest,
    responses((status = 200, body = FinishView),
              (status = 403, description = "Not let in, and why (`sign_in_refused`, `account_disabled`)", body = super::ErrorBody),
              (status = 409, description = "A test failed, and why", body = super::ErrorBody),
              (status = 429, description = "Too many failed sign-ins from this address (`rate_limited`)", body = super::ErrorBody),
              (status = 503, description = "Microsoft cannot be reached", body = super::ErrorBody)))]
pub async fn finish(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<FinishRequest>,
) -> Result<Response, ApiError> {
    let trip = state
        .accounts
        .microsoft()
        .returning(cookie_value(&headers, client.https).as_deref(), &body.state)
        .map_err(for_everyone)?;
    let purpose = trip.purpose();
    let person = async {
        if let Some(error) = &body.error {
            let why = body.error_description.as_deref().unwrap_or(error);
            let why: String = why.chars().filter(|c| !c.is_control()).take(500).collect();
            return Err(MicrosoftError::Refused(format!("Microsoft said: {why}")));
        }
        let code = body.code.as_deref().ok_or(MicrosoftError::Expired)?;
        state.accounts.microsoft().finish(trip, code).await
    };
    let mut res = match purpose {
        Purpose::SignIn => finish_sign_in(&state, &headers, &client, person).await?,
        Purpose::Test => {
            finish_test(&state, &headers, &extensions, person.await.map_err(for_admins)?).await?
        }
    };
    res.headers_mut().append(SET_COOKIE, cookie(client.https, "", 0)?);
    Ok(res)
}

async fn finish_sign_in(
    state: &AppState,
    headers: &HeaderMap,
    client: &ClientInfo,
    person: impl Future<Output = Result<Person, MicrosoftError>>,
) -> Result<Response, ApiError> {
    let origin = client.audit_origin();
    let microsoft = state.accounts.microsoft();
    // What Microsoft said is needed after the check too.
    let mut who = None;
    let user = limited_sign_in(state, &origin, async {
        let person = person.await.map_err(for_everyone)?;
        let admitted = microsoft.admit(&person, &origin).await.map_err(for_everyone)?;
        who = Some(person);
        match admitted {
            Admitted::Yes(user) => Ok(PasswordSignIn::Ok(user)),
            Admitted::Disabled => Ok(PasswordSignIn::Disabled),
            Admitted::Locked => Err(ApiError::SignInRefused(
                "The account is locked after too many wrong codes. Wait 15 minutes.".to_owned(),
            )),
        }
    })
    .await?;
    let person = who.ok_or_else(|| ApiError::internal("nobody signed in"))?;
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());

    let (stage, view) = if person.second_step || microsoft.vouches().await.map_err(for_everyone)? {
        (Stage::Full, FinishView::SignedIn { user: (&user).into() })
    } else {
        let (next, second_steps) = auth::next_step(state, user.id).await?;
        (
            Stage::MfaPending,
            FinishView::SecondStep {
                user: (&user).into(),
                next,
                second_steps,
            },
        )
    };
    let session = start_session(state, &user, client, agent, stage).await?;
    let mut res = Json(view).into_response();
    res.headers_mut().append(SET_COOKIE, session);
    Ok(res)
}

async fn finish_test(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
    person: Person,
) -> Result<Response, ApiError> {
    let (session, _) = load_session(headers, extensions, state).await?;
    let access = crate::access::Access::load(&state.store, session.user.id)
        .await
        .map_err(ApiError::internal)?;
    if session.mfa_pending || !access.admin {
        return Err(ApiError::Forbidden);
    }
    let matched = state
        .accounts
        .microsoft()
        .groups_of(&person)
        .await
        .map_err(group_error)?;
    Ok(Json(FinishView::Test(MicrosoftTest {
        username: person.username,
        name: person.name,
        email: person.email,
        groups: person.groups,
        too_many_groups: person.too_many_groups,
        matched: matched.into_iter().map(|g| g.name).collect(),
        second_step: person.second_step,
        windows_known: state
            .accounts
            .directory()
            .is_on()
            .await
            .map_err(ApiError::internal)?
            .then_some(person.windows_sid.is_some()),
    }))
    .into_response())
}

/// The Entra groups that give access (administrators).
#[utoipa::path(get, path = "/api/v2/auth/microsoft/groups", tag = "auth",
    responses((status = 200, body = [MicrosoftGroupView]), (status = 403, body = super::ErrorBody)))]
pub async fn groups(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<MicrosoftGroupView>>, ApiError> {
    require_admin(&caller)?;
    let all = state.accounts.microsoft().groups().await.map_err(group_error)?;
    Ok(Json(all.into_iter().map(Into::into).collect()))
}

/// Adds a group. Its members get in from their next sign-in.
#[utoipa::path(post, path = "/api/v2/auth/microsoft/groups", tag = "auth", request_body = MicrosoftGroupRequest,
    responses((status = 201, body = MicrosoftGroupView), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn add_group(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<MicrosoftGroupRequest>,
) -> Result<(StatusCode, Json<MicrosoftGroupView>), ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    let g = state
        .accounts
        .microsoft()
        .add_group(&body.into(), &caller.actor(), &caller.origin())
        .await
        .map_err(group_error)?;
    Ok((StatusCode::CREATED, Json(g.into())))
}

/// Changes a group; its members have the new roles and sites at once.
#[utoipa::path(put, path = "/api/v2/auth/microsoft/groups/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Group id")), request_body = MicrosoftGroupRequest,
    responses((status = 200, body = MicrosoftGroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn change_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<MicrosoftGroupRequest>,
) -> Result<Json<MicrosoftGroupView>, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    let g = state
        .accounts
        .microsoft()
        .change_group(id, &body.into(), &caller.actor(), &caller.origin())
        .await
        .map_err(group_error)?;
    Ok(Json(g.into()))
}

/// Takes a group away; its members lose what it gave at once.
#[utoipa::path(delete, path = "/api/v2/auth/microsoft/groups/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 204, description = "Gone"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    state
        .accounts
        .microsoft()
        .remove_group(id, &caller.actor(), &caller.origin())
        .await
        .map_err(group_error)?;
    Ok(StatusCode::NO_CONTENT)
}
