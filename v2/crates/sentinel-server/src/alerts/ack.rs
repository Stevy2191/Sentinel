//! Acknowledge from the message (phase 2, D10): a signed link that works
//! once, for a day, for the person the message went to and the problems in
//! it. It opens a page with a button; opening it changes nothing, since
//! mail scanners open links too. It can do nothing else, so it needs no
//! sign-in; what the person may do is checked again when it is used.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use sentinel_store::alerts::{self as store, About, Channel, Outgoing};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::users::{self, User};
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::email::Link;
use super::{number_setting, text_setting};
use crate::access::{Access, Permission};
use crate::problems::{self, Action, ActionRequest, MAX_AT_ONCE, ProblemError};
use crate::settings::Settings;

const CONTEXT: &str = "alert acknowledge link";
/// The most problems the page lists.
const LISTED: usize = 20;

/// What a link stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Claims {
    batch: i64,
    user: i64,
    expires: i64,
}

impl Claims {
    fn bytes(self) -> [u8; 24] {
        let mut out = [0; 24];
        out[..8].copy_from_slice(&self.batch.to_be_bytes());
        out[8..16].copy_from_slice(&self.user.to_be_bytes());
        out[16..].copy_from_slice(&self.expires.to_be_bytes());
        out
    }

    fn token(self, settings: &Settings) -> String {
        let mut out = self.bytes().to_vec();
        out.extend(settings.keys().sign(CONTEXT, &self.bytes()));
        B64.encode(out)
    }

    /// `None`: not ours, or expired.
    fn read(token: &str, settings: &Settings, now: i64) -> Option<Self> {
        // 24 bytes and the signature.
        if token.len() != 75 {
            return None;
        }
        let bytes = B64.decode(token).ok()?;
        let (claims, signature) = bytes.split_at_checked(24)?;
        if !settings.keys().verify(CONTEXT, claims, signature) {
            return None;
        }
        let number = |i: usize| Some(i64::from_be_bytes(claims.get(i..i + 8)?.try_into().ok()?));
        let c = Self {
            batch: number(0)?,
            user: number(8)?,
            expires: number(16)?,
        };
        (c.expires > now).then_some(c)
    }
}

/// Why a link did nothing.
#[derive(Debug, thiserror::Error)]
pub enum AckError {
    /// Wrong, used or expired, or its person may no longer use Sentinel.
    #[error("It works once and only for a while. Open the problem in Sentinel instead.")]
    BadLink,
    /// The person may not acknowledge these.
    #[error("You do not have permission to acknowledge this.")]
    Forbidden,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for AckError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// A problem on the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AckProblem {
    /// Its number.
    pub id: i64,
    /// What it is called.
    pub name: String,
    /// Severity.
    pub severity: String,
    /// `open`, `acknowledged` or `closed`.
    pub state: &'static str,
    /// Who acknowledged it.
    pub acked_by: Option<String>,
}

/// What a link is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AckView {
    /// Who will have acknowledged.
    pub person: String,
    /// How many can still be acknowledged.
    pub open: usize,
    /// How many the message was about.
    pub total: usize,
    /// The first of them, those that can be acknowledged first.
    pub problems: Vec<AckProblem>,
}

/// Whether only one person reads what is sent there. Not text messages,
/// which have room for one link, and not ntfy topics without a sign-in,
/// which anyone can read who knows the name.
pub fn is_private(c: &Channel) -> bool {
    match c.kind.as_str() {
        "email" | "webex" | "pushover" => true,
        "ntfy" => c.secrets.is_some(),
        _ => false,
    }
}

fn waits(p: &About) -> bool {
    p.open && !p.acked
}

/// The link for a message about to be sent; `None`: nothing to acknowledge,
/// or not by this person, or links are off.
pub async fn link(
    store_: &Store,
    settings: &Settings,
    batch: i64,
    m: &Outgoing,
) -> Result<Option<Link>, StoreError> {
    let Some(user) = m.user_id.filter(|_| m.kind != "test") else {
        return Ok(None);
    };
    let hours = number_setting(settings, "alerts.ack_link_hours")
        .await
        .unwrap_or(0);
    let Some(url) = text_setting(settings, "general.external_url").await else {
        return Ok(None);
    };
    if hours <= 0 {
        return Ok(None);
    }
    let mut conn = store_.pool().acquire().await?;
    let open = store::about(&mut conn, batch, user)
        .await?
        .iter()
        .filter(|p| waits(p))
        .count();
    if open == 0 || !Access::read(&mut conn, user).await?.can(Permission::ProblemsAct) {
        return Ok(None);
    }
    let token = Claims {
        batch,
        user,
        expires: crate::health::now() + hours * 3_600,
    }
    .token(settings);
    Ok(Some(Link {
        label: if open == 1 {
            "Acknowledge".to_owned()
        } else {
            format!("Acknowledge all {open}")
        },
        // After the #, so that no server or proxy logs it.
        url: format!("{}/acknowledge#token={token}", url.trim_end_matches('/')),
    }))
}

async fn open(
    conn: &mut PgConnection,
    settings: &Settings,
    token: &str,
) -> Result<(Claims, User, Vec<About>), AckError> {
    let claims = Claims::read(token, settings, crate::health::now()).ok_or(AckError::BadLink)?;
    if number_setting(settings, "alerts.ack_link_hours").await == Some(0)
        || store::ack_link_used(conn, claims.batch).await?
    {
        return Err(AckError::BadLink);
    }
    let user = users::get(conn, claims.user)
        .await?
        .filter(|u| !u.disabled)
        .ok_or(AckError::BadLink)?;
    let about = store::about(conn, claims.batch, claims.user).await?;
    if about.is_empty() {
        return Err(AckError::BadLink);
    }
    Ok((claims, user, about))
}

fn view(user: &User, mut about: Vec<About>) -> AckView {
    about.sort_by_key(|p| !waits(p));
    AckView {
        person: if user.display_name.is_empty() {
            user.username.clone()
        } else {
            user.display_name.clone()
        },
        open: about.iter().filter(|p| waits(p)).count(),
        total: about.len(),
        problems: about
            .into_iter()
            .take(LISTED)
            .map(|p| AckProblem {
                id: p.id,
                name: p.name,
                severity: p.severity,
                state: match (p.open, p.acked) {
                    (false, _) => "closed",
                    (true, true) => "acknowledged",
                    (true, false) => "open",
                },
                acked_by: p.acked_by,
            })
            .collect(),
    }
}

/// What a link is for; changes nothing.
pub async fn check(store_: &Store, settings: &Settings, token: &str) -> Result<AckView, AckError> {
    let mut conn = store_.pool().acquire().await?;
    let (_, user, about) = open(&mut conn, settings, token).await?;
    Ok(view(&user, about))
}

/// Acknowledges what is still open, in the name of the person the message
/// went to, and uses the link up.
pub async fn acknowledge(
    store_: &Store,
    settings: &Settings,
    token: &str,
    origin: &Origin,
) -> Result<AckView, AckError> {
    let mut conn = store_.pool().acquire().await?;
    let (claims, user, about) = open(&mut conn, settings, token).await?;
    let access = Access::read(&mut conn, user.id).await?;
    if !access.can(Permission::ProblemsAct) {
        return Err(AckError::Forbidden);
    }
    let ids: Vec<i64> = about.iter().filter(|p| waits(p)).map(|p| p.id).collect();
    if ids.is_empty() {
        return Ok(view(&user, about));
    }
    if !store::use_ack_link(&mut conn, claims.batch).await? {
        return Err(AckError::BadLink);
    }
    let mut allowed = false;
    for ids in ids.chunks(MAX_AT_ONCE) {
        let req = ActionRequest {
            ids: ids.to_vec(),
            action: Action::Acknowledge {
                sticky: true,
                stop_escalation: true,
            },
            note: String::new(),
            by_link: true,
        };
        let actor = Actor::user(user.id, &user.username);
        match problems::act(store_, &access, &req, &actor, origin, crate::health::now()).await {
            Ok(_) => allowed = true,
            Err(ProblemError::NotFound | ProblemError::Forbidden) => {}
            Err(ProblemError::Store(e)) => return Err(e.into()),
            Err(ProblemError::Invalid(_)) => return Err(AckError::BadLink),
        }
    }
    if !allowed {
        return Err(AckError::Forbidden);
    }
    let about = store::about(&mut conn, claims.batch, claims.user).await?;
    Ok(view(&user, about))
}
