//! Tickets at a service desk (phase 2, D13): the connection to Zoho Desk,
//! who gets which ticket, and the ticket of a problem. [`work`] talks to the
//! desk, [`text`] writes what it hears. Developer notes:
//! `v2/docs/dev/ticketing.md`; user-facing: `v2/help/zoho-desk.md`.

pub mod text;
pub mod work;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};

use secrecy::{ExposeSecret, SecretString};
use sentinel_notify::{Outbound, SendError};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::tickets::{self as store, Desk};
use sentinel_store::{Store, StoreError};
use sentinel_tickets::zoho::{self, Client, DataCenter, Servers, ZohoDesk};
use sentinel_tickets::{Field, Route};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::alerts::actions::{self, Condition, ConditionKind, rank};
use crate::settings::Settings;

/// The only desk so far.
pub(crate) const ZOHO: &str = "zoho";
/// Most routes.
const MAX_ROUTES: usize = 50;
/// Most fields filled in on one ticket.
const MAX_FIELDS: usize = 20;
/// A month.
const MAX_REUSE_HOURS: u32 = 31 * 24;
const SECRETS: &str = "desk:zoho";

/// Something at the desk: a department or a person. The name is kept to
/// show it when the desk cannot be asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// Id at the desk.
    pub id: String,
    /// Its name.
    #[serde(default)]
    pub name: String,
}

impl From<sentinel_tickets::Choice> for Choice {
    fn from(c: sentinel_tickets::Choice) -> Self {
        Self {
            id: c.id,
            name: c.name,
        }
    }
}

/// A field of a ticket and what goes into it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldValue {
    /// Id at the desk.
    pub id: String,
    /// Its name there.
    #[serde(default)]
    pub name: String,
    /// The value, as the desk spells it.
    pub value: String,
}

/// The fields people fill in on tickets, and with what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UsedFields {
    /// The fields, the most used first.
    pub fields: Vec<Choice>,
    /// What tickets had in them, in the same order; empty: nothing. Each
    /// combination once, the most common first.
    pub used: Vec<Vec<String>>,
}

/// Where a ticket goes and what it is filed as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = TicketPlace)]
pub struct Place {
    /// Department.
    pub department: Choice,
    /// Person; null: nobody yet.
    #[serde(default)]
    pub assignee: Option<Choice>,
    /// Fields to fill in, such as categories.
    #[serde(default)]
    pub fields: Vec<FieldValue>,
    /// The category, from before there were `fields`. Still understood.
    #[serde(default, skip_serializing)]
    pub category: Option<String>,
}

impl Place {
    /// The way to the desk, with the fields that every ticket has. A field
    /// of the place itself goes before one of those.
    fn route(&self, every: &[FieldValue]) -> Route {
        let own = |f: &&FieldValue| self.fields.iter().all(|x| x.id != f.id);
        Route {
            department: self.department.id.clone(),
            assignee: self.assignee.as_ref().map(|a| a.id.clone()),
            fields: every
                .iter()
                .filter(own)
                .chain(&self.fields)
                .map(|f| Field {
                    id: f.id.clone(),
                    value: f.value.clone(),
                })
                .collect(),
        }
    }

    /// Moves a category from before there were fields to them.
    fn renew(&mut self) {
        if let Some(value) = self.category.take().filter(|c| !c.trim().is_empty())
            && self.fields.iter().all(|f| f.id != "category")
        {
            self.fields.push(FieldValue {
                id: "category".to_owned(),
                name: "Category".to_owned(),
                value,
            });
        }
    }
}

/// Tickets of some problems go somewhere else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Routing {
    /// Which problems.
    pub when: Condition,
    /// Where to.
    pub to: Place,
}

/// What is set for the desk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DeskSettings {
    /// Organization, for accounts that belong to several.
    pub organization: Option<Choice>,
    /// Email of the contact that tickets are filed under; the desk makes it
    /// when it doesn't know it.
    pub contact_email: String,
    /// The desk's name for an open ticket.
    pub open_status: String,
    /// The desk's name for a closed ticket.
    pub closed_status: String,
    /// Tickets of this severity and up stay open when the problem is over,
    /// until a person says what fixed it; null: every ticket closes by
    /// itself.
    pub wait_from: Option<String>,
    /// The same thing failing again within so many hours goes on with its
    /// closed ticket; 0: it gets a new one.
    pub reuse_hours: u32,
    /// Looked at in order; the first that fits decides.
    pub routes: Vec<Routing>,
    /// Where everything else goes.
    pub otherwise: Option<Place>,
    /// Fields to fill in on every ticket, unless its route fills in the
    /// same field.
    pub fields: Vec<FieldValue>,
}

impl Default for DeskSettings {
    fn default() -> Self {
        Self {
            organization: None,
            contact_email: String::new(),
            open_status: "Open".to_owned(),
            closed_status: "Closed".to_owned(),
            wait_from: Some("high".to_owned()),
            reuse_hours: 24,
            routes: Vec::new(),
            otherwise: None,
            fields: Vec::new(),
        }
    }
}

/// What people change.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct DeskInput {
    /// It is in use. Turning it off drops what the desk still had to hear.
    pub enabled: bool,
    /// The rest.
    #[serde(flatten)]
    pub settings: DeskSettings,
}

/// The connection to Zoho Desk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DeskView {
    /// Sentinel can sign in there.
    pub connected: bool,
    /// It is in use.
    pub enabled: bool,
    /// Data center (`us`, `eu`...).
    pub data_center: Option<String>,
    /// The Self Client's id.
    pub client_id: Option<String>,
    /// What the Self Client's code must allow.
    pub scopes: &'static str,
    /// What is set.
    #[serde(flatten)]
    pub settings: DeskSettings,
    /// What keeps it from working, if anything.
    pub not_ready: Option<String>,
    /// It could not be reached; the next try is then (RFC 3339).
    pub paused_until: Option<String>,
    /// What went wrong last.
    pub last_error: Option<String>,
}

/// To connect: a Self Client from Zoho's API console and its one-time code.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectInput {
    /// `us`, `eu`, `in`, `au`, `ca`, `jp`, `cn`, `sa`, `sg` or `ae`.
    pub data_center: String,
    /// Client ID.
    pub client_id: String,
    /// Client secret.
    pub client_secret: String,
    /// The code it generated; it works once, for a few minutes.
    pub code: String,
}

/// Asks for a test ticket.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = TicketTestInput)]
pub struct TestInput {
    /// Where to; null: where everything else goes.
    #[serde(default)]
    pub to: Option<Place>,
    /// Leave it open; otherwise it is closed with a resolution at once.
    #[serde(default)]
    pub keep_open: bool,
}

/// The test ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TestTicket {
    /// Its number.
    pub number: String,
    /// Its page.
    pub url: Option<String>,
}

/// The ticket that Sentinel opened for a problem, as the desk had it when
/// Sentinel last looked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProblemTicket {
    /// `new` (being opened), `open`, `on_hold`, `closed`, `gone` (deleted or
    /// merged there), `failed` or `canceled`.
    pub state: String,
    /// Number.
    pub number: Option<String>,
    /// Its page.
    pub url: Option<String>,
    /// The desk's word for its state.
    pub status: Option<String>,
    /// Who has it.
    pub assignee: Option<String>,
    /// The problem is over and the ticket waits for a comment that says what
    /// fixed it.
    pub waits_for_fix: bool,
}

/// The service desk and one problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TicketState {
    /// The ticket that Sentinel opened; null when there is none, or a person
    /// entered it.
    pub ticket: Option<ProblemTicket>,
    /// One can be opened with the action `open_ticket`.
    pub can_open: bool,
}

/// Why something about the desk failed.
#[derive(Debug, thiserror::Error)]
pub enum DeskError {
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// It cannot be done now.
    #[error("{0}")]
    NotNow(String),
    /// The desk said no, or nothing.
    #[error("{0}")]
    Desk(SendError),
    /// Sealing failed.
    #[error(transparent)]
    Secrets(#[from] crate::secrets::SecretsError),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for DeskError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl From<SendError> for DeskError {
    fn from(e: SendError) -> Self {
        Self::Desk(e)
    }
}

/// What Sentinel signs in with.
#[derive(Serialize, Deserialize)]
struct Keys {
    data_center: String,
    client_id: String,
    client_secret: String,
    refresh_token: String,
}

impl Keys {
    fn data_center(&self) -> DataCenter {
        serde_json::from_value(json!(self.data_center)).unwrap_or_default()
    }
}

/// What came of asking for a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// The desk will hear of it in a moment.
    Yes,
    /// It has one already.
    Has,
    /// The desk is not set up; why.
    NotReady(String),
}

/// What makes a connection another one, and the connection.
type Connection = (String, Arc<ZohoDesk>);

/// The connection that was used last. Zoho gives out only ten access tokens
/// in ten minutes, so everything shares one.
static DESK: LazyLock<Mutex<Option<Connection>>> = LazyLock::new(Mutex::default);

/// The service. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Tickets {
    store: Store,
    settings: Settings,
    out: Outbound,
    servers: Option<Servers>,
}

fn settings_of(d: Option<&Desk>) -> DeskSettings {
    // One that this version cannot read (after going back to an older one)
    // starts afresh, and is not ready until someone looks at it.
    let mut s: DeskSettings = d
        .and_then(|d| serde_json::from_value(d.settings.clone()).ok())
        .unwrap_or_default();
    s.routes.iter_mut().for_each(|r| r.to.renew());
    if let Some(p) = &mut s.otherwise {
        p.renew();
    }
    s
}

fn missing(d: Option<&Desk>, s: &DeskSettings) -> Option<String> {
    let why = match d {
        None | Some(Desk { secrets: None, .. }) => "Connect Zoho Desk first.",
        _ if s.contact_email.is_empty() => "Enter the contact's email address.",
        _ if s.otherwise.is_none() => "Choose where tickets go.",
        _ => return None,
    };
    Some(why.to_owned())
}

/// Whether tickets can be opened now; if not, why.
async fn ready(conn: &mut PgConnection) -> Result<Result<(Desk, DeskSettings), String>, StoreError> {
    let d = store::desk(conn, ZOHO).await?;
    let s = settings_of(d.as_ref());
    Ok(match (missing(d.as_ref(), &s), d) {
        (Some(why), _) => Err(why),
        (None, Some(d)) if d.enabled => Ok((d, s)),
        _ => Err("Zoho Desk is turned off.".to_owned()),
    })
}

/// Gets a problem its ticket: the one from when the same thing failed a
/// short while ago, or a new one. The desk hears of it with [`work`].
pub async fn start(conn: &mut PgConnection, problem_id: i64) -> Result<Started, StoreError> {
    if store::has_ticket(conn, problem_id).await? {
        return Ok(Started::Has);
    }
    let (desk, s) = match ready(conn).await? {
        Ok(x) => x,
        Err(why) => return Ok(Started::NotReady(why)),
    };
    let hours = i32::try_from(s.reuse_hours).unwrap_or(0);
    let (ticket, kind) = match store::earlier(conn, problem_id, hours).await? {
        Some(t) => (t, "again"),
        None => (store::create(conn, desk.id).await?, "open"),
    };
    store::link(conn, problem_id, ticket).await?;
    store::queue(conn, ticket, kind, problem_id).await?;
    Ok(Started::Yes)
}

/// The ticket Sentinel opened for a problem, and whether it could open one.
pub async fn of_problem(conn: &mut PgConnection, id: i64) -> Result<TicketState, StoreError> {
    let can_open = !store::has_ticket(conn, id).await? && ready(conn).await?.is_ok();
    let ticket = store::of_problem(conn, id).await?.map(|t| ProblemTicket {
        state: t.state,
        number: t.number,
        url: t.url,
        status: t.status,
        assignee: t.assignee,
        waits_for_fix: t.waits,
    });
    Ok(TicketState { ticket, can_open })
}

impl Tickets {
    /// The service.
    pub fn new(store: Store, settings: Settings, out: Outbound) -> Self {
        Self {
            store,
            settings,
            out,
            servers: None,
        }
    }

    /// The same with other servers for Zoho (tests).
    #[must_use]
    pub fn at(mut self, servers: Servers) -> Self {
        self.servers = Some(servers);
        self
    }

    fn keys(&self, d: &Desk) -> Result<Keys, DeskError> {
        let broken =
            || DeskError::NotNow("Sentinel's sign-in cannot be read. Connect Zoho Desk again.".to_owned());
        let sealed = d
            .secrets
            .as_ref()
            .ok_or_else(|| DeskError::NotNow("Connect Zoho Desk first.".to_owned()))?;
        let plain = self.settings.keys().open(SECRETS, sealed).map_err(|_| broken())?;
        serde_json::from_slice(&plain).map_err(|_| broken())
    }

    fn servers_of(&self, dc: DataCenter) -> Servers {
        self.servers.clone().unwrap_or_else(|| dc.servers())
    }

    fn client(&self, k: &Keys, s: &DeskSettings) -> Result<Arc<ZohoDesk>, DeskError> {
        let settings = zoho::Settings {
            data_center: k.data_center(),
            client: Client {
                id: k.client_id.clone(),
                secret: SecretString::from(k.client_secret.clone()),
            },
            refresh_token: SecretString::from(k.refresh_token.clone()),
            organization: s.organization.as_ref().map(|o| o.id.clone()),
            contact_email: s.contact_email.clone(),
            open_status: s.open_status.clone(),
            closed_status: s.closed_status.clone(),
        };
        let servers = self.servers_of(settings.data_center);
        // Everything that makes it another connection. It stays in memory,
        // where the token is anyway.
        let key = format!(
            "{servers:?}\n{}\n{}\n{:?}\n{}\n{}\n{}",
            k.client_id,
            settings.refresh_token.expose_secret(),
            settings.organization,
            settings.contact_email,
            settings.open_status,
            settings.closed_status
        );
        let mut last = DESK
            .lock()
            .map_err(|_| DeskError::NotNow("The connection is broken. Restart Sentinel.".to_owned()))?;
        if let Some((k, desk)) = last.as_ref()
            && *k == key
        {
            return Ok(desk.clone());
        }
        let desk = Arc::new(ZohoDesk::with_servers(self.out.clone(), settings, servers));
        *last = Some((key, desk.clone()));
        Ok(desk)
    }

    fn view(&self, d: Option<&Desk>) -> DeskView {
        let s = settings_of(d);
        let keys = d.filter(|d| d.secrets.is_some()).map(|d| self.keys(d));
        let broken = match &keys {
            Some(Err(e)) => Some(e.to_string()),
            _ => None,
        };
        let keys = keys.and_then(Result::ok);
        DeskView {
            connected: keys.is_some(),
            enabled: d.is_some_and(|d| d.enabled),
            data_center: keys.as_ref().map(|k| k.data_center.clone()),
            client_id: keys.map(|k| k.client_id),
            scopes: zoho::SCOPES,
            not_ready: broken.or_else(|| missing(d, &s)),
            paused_until: d.and_then(|d| d.paused_until).map(crate::ingest::rfc3339),
            last_error: d.and_then(|d| d.last_error.clone()),
            settings: s,
        }
    }

    /// The connection, without its secrets.
    pub async fn read(&self) -> Result<DeskView, StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(self.view(store::desk(&mut conn, ZOHO).await?.as_ref()))
    }

    /// Trades the one-time code for a lasting sign-in and saves it.
    pub async fn connect(
        &self,
        input: &ConnectInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<DeskView, DeskError> {
        let mut e = BTreeMap::new();
        for (field, text) in [
            ("client_id", &input.client_id),
            ("client_secret", &input.client_secret),
            ("code", &input.code),
        ] {
            let text = text.trim();
            if text.is_empty() || text.len() > 500 || !text.bytes().all(|b| b.is_ascii_graphic()) {
                e.insert(field.to_owned(), "Copy it from Zoho's API console.".to_owned());
            }
        }
        let dc: DataCenter = match serde_json::from_value(json!(input.data_center)) {
            Ok(dc) => dc,
            Err(_) => {
                e.insert("data_center".to_owned(), "Choose a data center.".to_owned());
                DataCenter::default()
            }
        };
        if !e.is_empty() {
            return Err(DeskError::Invalid(e));
        }
        let client = Client {
            id: input.client_id.trim().to_owned(),
            secret: SecretString::from(input.client_secret.trim().to_owned()),
        };
        let code = SecretString::from(input.code.trim().to_owned());
        let token = zoho::connect(&self.out, &self.servers_of(dc), &client, &code).await?;
        let keys = Keys {
            data_center: input.data_center.clone(),
            client_id: client.id,
            client_secret: client.secret.expose_secret().to_owned(),
            refresh_token: token.expose_secret().to_owned(),
        };
        let mut tx = self.store.pool().begin().await?;
        let was = store::lock_desk(&mut tx, ZOHO).await?;
        let mut s = settings_of(was.as_ref());
        // The code is used up, so what Zoho gave for it is saved even when
        // this fails; the page asks again.
        let plain = DeskSettings {
            organization: None,
            ..s.clone()
        };
        let orgs: Vec<Choice> = match self.client(&keys, &plain)?.organizations().await {
            Ok(all) => all.into_iter().map(Choice::from).collect(),
            Err(e) => {
                tracing::warn!(error = %e.message, "reading the organizations from Zoho Desk failed");
                Vec::new()
            }
        };
        let kept = s
            .organization
            .as_ref()
            .is_some_and(|o| orgs.iter().any(|x| x.id == o.id));
        if !kept && !orgs.is_empty() {
            s.organization = <[Choice; 1]>::try_from(orgs).ok().map(|[one]| one);
        }
        let plain = zeroize::Zeroizing::new(serde_json::to_string(&keys).unwrap_or_default());
        let sealed = self.settings.keys().seal(SECRETS, plain.as_bytes())?;
        let enabled = was.as_ref().is_none_or(|d| d.enabled || d.secrets.is_none());
        let after = self.save_desk(&mut tx, enabled, &s, Some(&sealed)).await?;
        self.record(&mut tx, was.as_ref(), after.as_ref(), true, actor, origin)
            .await?;
        tx.commit().await?;
        Ok(self.view(after.as_ref()))
    }

    async fn save_desk(
        &self,
        conn: &mut PgConnection,
        enabled: bool,
        s: &DeskSettings,
        sealed: Option<&[u8]>,
    ) -> Result<Option<Desk>, StoreError> {
        let value =
            serde_json::to_value(s).map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))?;
        store::save_desk(conn, ZOHO, enabled, &value, sealed).await?;
        store::desk(conn, ZOHO).await
    }

    /// For the audit log: no secrets.
    async fn record(
        &self,
        conn: &mut PgConnection,
        was: Option<&Desk>,
        now: Option<&Desk>,
        signed_in: bool,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), StoreError> {
        let mut about = async |d: &Desk| -> Result<Value, StoreError> {
            let v = self.view(Some(d));
            let s = &v.settings;
            let fields = |all: &[FieldValue]| {
                let all: Vec<String> = all.iter().map(|f| format!("{}: {}", f.name, f.value)).collect();
                all.join(", ")
            };
            let place = |p: &Place| {
                let mut out = p.department.name.clone();
                if let Some(a) = &p.assignee {
                    out += &format!(", {}", a.name);
                }
                if !p.fields.is_empty() {
                    out += &format!(" ({})", fields(&p.fields));
                }
                out
            };
            let mut routes = Vec::new();
            for r in &s.routes {
                let when = actions::in_words(conn, std::slice::from_ref(&r.when)).await?;
                routes.push(format!("{}: {}", when.join(" "), place(&r.to)));
            }
            Ok(json!({
                "connected": v.connected,
                "enabled": v.enabled,
                "data_center": v.data_center,
                "client_id": v.client_id,
                "organization": s.organization.as_ref().map(|o| &o.name),
                "contact_email": s.contact_email,
                "open_status": s.open_status,
                "closed_status": s.closed_status,
                "wait_from": s.wait_from,
                "reuse_hours": s.reuse_hours,
                "routes": routes,
                "otherwise": s.otherwise.as_ref().map(place),
                "fields": fields(&s.fields),
            }))
        };
        let before = match was {
            Some(d) => Some(about(d).await?),
            None => None,
        };
        let mut after = match now {
            Some(d) => Some(about(d).await?),
            None => None,
        };
        if let Some(a) = after.as_mut().filter(|_| signed_in && before.is_some()) {
            a["sign_in"] = json!("renewed");
        }
        let change = Change {
            object_type: "service_desk",
            object_id: ZOHO,
            action: match (&before, &after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before,
            after,
        };
        audit::record_change(conn, actor, origin, &change).await.map(drop)
    }

    /// Changes the settings.
    pub async fn save(
        &self,
        input: &DeskInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<DeskView, DeskError> {
        let mut tx = self.store.pool().begin().await?;
        let was = store::lock_desk(&mut tx, ZOHO)
            .await?
            .filter(|d| d.secrets.is_some())
            .ok_or_else(|| DeskError::NotNow("Connect Zoho Desk first.".to_owned()))?;
        let s = check(&mut tx, &input.settings).await?;
        let after = self
            .save_desk(&mut tx, input.enabled, &s, was.secrets.as_deref())
            .await?;
        self.record(&mut tx, Some(&was), after.as_ref(), false, actor, origin)
            .await?;
        tx.commit().await?;
        Ok(self.view(after.as_ref()))
    }

    /// Forgets the sign-in. Tickets at the desk stay as they are.
    pub async fn disconnect(&self, actor: &Actor, origin: &Origin) -> Result<(), DeskError> {
        let mut tx = self.store.pool().begin().await?;
        let Some(was) = store::lock_desk(&mut tx, ZOHO)
            .await?
            .filter(|d| d.secrets.is_some())
        else {
            return Ok(());
        };
        let s = settings_of(Some(&was));
        let after = self.save_desk(&mut tx, was.enabled, &s, None).await?;
        self.record(&mut tx, Some(&was), after.as_ref(), false, actor, origin)
            .await?;
        tx.commit().await?;
        if let Ok(mut last) = DESK.lock() {
            *last = None;
        }
        Ok(())
    }

    /// A connection with what is saved, for the lists.
    async fn saved(&self) -> Result<(Arc<ZohoDesk>, DeskSettings), DeskError> {
        let mut conn = self.store.pool().acquire().await?;
        let d = store::desk(&mut conn, ZOHO)
            .await?
            .ok_or_else(|| DeskError::NotNow("Connect Zoho Desk first.".to_owned()))?;
        let s = settings_of(Some(&d));
        Ok((self.client(&self.keys(&d)?, &s)?, s))
    }

    /// The organizations of the account.
    pub async fn organizations(&self) -> Result<Vec<Choice>, DeskError> {
        let all = self.saved().await?.0.organizations().await?;
        Ok(all.into_iter().map(Choice::from).collect())
    }

    /// The departments.
    pub async fn departments(&self) -> Result<Vec<Choice>, DeskError> {
        let all = self.saved().await?.0.departments().await?;
        Ok(all.into_iter().map(Choice::from).collect())
    }

    /// The people of a department.
    pub async fn people(&self, department: &str) -> Result<Vec<Choice>, DeskError> {
        let all = self.saved().await?.0.agents(department).await?;
        Ok(all.into_iter().map(Choice::from).collect())
    }

    /// The fields people fill in on tickets of a department.
    pub async fn fields(&self, department: &str) -> Result<UsedFields, DeskError> {
        let found = self.saved().await?.0.used_fields(department).await?;
        Ok(UsedFields {
            fields: found.fields.into_iter().map(Choice::from).collect(),
            used: found.used,
        })
    }

    /// Opens a ticket whose title begins with "[Sentinel test]", comments on
    /// it, and closes it with a resolution.
    pub async fn test(&self, input: &TestInput, actor: &Actor) -> Result<TestTicket, DeskError> {
        let (desk, s) = self.saved().await?;
        if s.contact_email.is_empty() {
            return Err(DeskError::NotNow(
                "Enter the contact's email address first.".to_owned(),
            ));
        }
        let to = match &input.to {
            Some(p) => check_place(p).map_err(|why| DeskError::NotNow(why.to_owned()))?,
            None => s
                .otherwise
                .ok_or_else(|| DeskError::NotNow("Choose where tickets go first.".to_owned()))?,
        };
        let t = desk
            .open(&text::test_ticket(&actor.name, to.route(&s.fields)))
            .await?;
        desk.comment(&t.id, &text::says("this is what an update looks like."), None)
            .await?;
        if !input.keep_open {
            let change = zoho::Change {
                resolution: Some(text::test_resolution()),
                state: Some(zoho::NewState::Closed),
                ..zoho::Change::default()
            };
            desk.change(&t.id, &change).await?;
        }
        Ok(TestTicket {
            number: t.number,
            url: t.url,
        })
    }
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit())
}

fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (text.chars().count() <= max && !text.contains(char::is_control)).then(|| text.to_owned())
}

fn check_fields(all: &[FieldValue]) -> Result<Vec<FieldValue>, &'static str> {
    if all.len() > MAX_FIELDS {
        return Err("Fill in at most 20 fields.");
    }
    let mut out: Vec<FieldValue> = Vec::new();
    for f in all {
        let name = clean(&f.name, 200).filter(|_| zoho::is_field(&f.id));
        let name = name.ok_or("Choose a field that Zoho Desk has.")?;
        let value = clean(&f.value, zoho::VALUE_LIMIT).ok_or("Keep the values under 100 characters.")?;
        if value.is_empty() {
            continue;
        }
        if out.iter().any(|x| x.id == f.id) {
            return Err("Fill in each field once.");
        }
        out.push(FieldValue {
            name: if name.is_empty() { f.id.clone() } else { name },
            id: f.id.clone(),
            value,
        });
    }
    Ok(out)
}

fn check_place(p: &Place) -> Result<Place, &'static str> {
    let mut p = p.clone();
    p.renew();
    let choice = |c: &Choice| {
        clean(&c.name, 200).filter(|_| is_id(&c.id)).map(|name| Choice {
            id: c.id.clone(),
            name,
        })
    };
    Ok(Place {
        department: choice(&p.department).ok_or("Choose a department.")?,
        assignee: match &p.assignee {
            Some(a) => Some(choice(a).ok_or("Choose a person.")?),
            None => None,
        },
        fields: check_fields(&p.fields)?,
        category: None,
    })
}

async fn check(conn: &mut PgConnection, input: &DeskSettings) -> Result<DeskSettings, DeskError> {
    let mut s = input.clone();
    let mut e = BTreeMap::new();
    let mut bad = |field: &str, why: &str| {
        e.insert(field.to_owned(), why.to_owned());
    };
    if s.organization.as_ref().is_some_and(|o| !is_id(&o.id)) {
        bad("organization", "Choose an organization.");
    }
    s.contact_email = s.contact_email.trim().to_owned();
    let email = &s.contact_email;
    let fine = email.len() <= 255
        && !email.contains(char::is_whitespace)
        && email
            .split_once('@')
            .is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.') && !domain.contains('@'));
    if !fine {
        bad("contact_email", "Enter an email address.");
    }
    for (field, text) in [
        ("open_status", &mut s.open_status),
        ("closed_status", &mut s.closed_status),
    ] {
        match clean(text, 100).filter(|t| !t.is_empty()) {
            Some(t) => *text = t,
            None => bad(field, "Enter the name of the status."),
        }
    }
    if s.wait_from.as_ref().is_some_and(|w| rank(w).is_none()) {
        bad("wait_from", "Choose a severity.");
    }
    if s.reuse_hours > MAX_REUSE_HOURS {
        bad("reuse_hours", "Use at most 744 hours.");
    }
    if s.routes.len() > MAX_ROUTES {
        bad("routes", "Use at most 50 routes.");
    }
    for r in s.routes.iter_mut().take(MAX_ROUTES) {
        if matches!(r.when.is, ConditionKind::TimePeriod { .. }) {
            bad("routes", "A time cannot decide where a ticket goes.");
        } else if let Err(why) = actions::check_condition(conn, &mut r.when).await? {
            bad("routes", why);
        }
        match check_place(&r.to) {
            Ok(p) => r.to = p,
            Err(why) => bad("routes", why),
        }
    }
    match s.otherwise.as_ref().map(check_place) {
        Some(Ok(p)) => s.otherwise = Some(p),
        Some(Err(why)) => bad("otherwise", why),
        None => bad("otherwise", "Choose a department."),
    }
    match check_fields(&s.fields) {
        Ok(all) => s.fields = all,
        Err(why) => bad("fields", why),
    }
    if e.is_empty() {
        Ok(s)
    } else {
        Err(DeskError::Invalid(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_and_disaster_wait_unless_changed() {
        let s: DeskSettings = serde_json::from_value(json!({})).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.wait_from.as_deref(), Some("high"));
        let s: DeskSettings =
            serde_json::from_value(json!({"wait_from": null})).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.wait_from, None);
    }

    #[test]
    fn places_need_ids_from_the_desk() {
        let place = |id: &str| Place {
            department: Choice {
                id: id.to_owned(),
                name: " IT ".to_owned(),
            },
            assignee: None,
            fields: Vec::new(),
            category: Some(" ".to_owned()),
        };
        let p = check_place(&place("11")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.department.name.as_str(), p.fields), ("IT", Vec::new()));
        assert!(check_place(&place("../11")).is_err());
    }

    fn field(id: &str, value: &str) -> FieldValue {
        FieldValue {
            id: id.to_owned(),
            name: String::new(),
            value: value.to_owned(),
        }
    }

    #[test]
    fn fields_are_the_desks_own_and_there_once() {
        let ok = check_fields(&[field("cf_type", " Incident "), field("cf_area", "")]);
        let ok = ok.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ok.len(), 1, "empty ones are left out");
        assert_eq!(
            (ok[0].name.as_str(), ok[0].value.as_str()),
            ("cf_type", "Incident")
        );
        assert!(check_fields(&[field("status", "Closed")]).is_err());
        assert!(check_fields(&[field("cf_a", "1"), field("cf_a", "2")]).is_err());
    }

    #[test]
    fn a_place_goes_before_what_every_ticket_has() {
        let mut p: Place = serde_json::from_value(json!({"department": {"id": "11"}, "category": "Network",
                                          "fields": [{"id": "cf_type", "value": "Request"}]}))
        .unwrap_or_else(|e| panic!("{e}"));
        p.renew();
        let r = p.route(&[field("cf_type", "Incident"), field("cf_impact", "Low")]);
        let all: Vec<(&str, &str)> = r
            .fields
            .iter()
            .map(|f| (f.id.as_str(), f.value.as_str()))
            .collect();
        assert_eq!(
            all,
            [
                ("cf_impact", "Low"),
                ("cf_type", "Request"),
                ("category", "Network")
            ]
        );
    }
}
