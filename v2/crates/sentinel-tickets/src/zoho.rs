//! Zoho Desk, over its REST API with OAuth.
//!
//! The administrator makes a "Self Client" in Zoho's API console and pastes
//! its id, its secret and a one-time code. [`connect`] trades the code for
//! a refresh token, which stays valid until someone revokes it.
//! [`ZohoDesk`] gets hour-long access tokens with it as needed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{Method, Url};
use secrecy::{ExposeSecret, SecretString};
use sentinel_notify::outbound::{Answer, Call};
use sentinel_notify::{Invalid, Outbound, Retry, SendError, Severity};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use crate::{Choice, Comment, NewTicket, State, Ticket, UsedFields};

const NAME: &str = "Zoho Desk";
/// What the Self Client's code must allow.
pub const SCOPES: &str = "Desk.tickets.ALL,Desk.search.READ,Desk.basic.READ,Desk.contacts.CREATE";

/// Zoho's own limits.
const SUBJECT_LIMIT: usize = 255;
const TEXT_LIMIT: usize = 65_535;
const COMMENT_LIMIT: usize = 32_000;
/// Most departments or people listed.
const PAGE: usize = 200;
const MAX_PAGES: usize = 10;
/// Most bytes of an answer read: a hundred tickets come with their texts.
const ANSWER_LIMIT: usize = 8 * 1024 * 1024;
/// Zoho's own fields that sort tickets, and their names.
const SORTING: [(&str, &str); 3] = [
    ("category", "Category"),
    ("subCategory", "Sub Category"),
    ("classification", "Classification"),
];
/// Tickets asked for at once when looking which fields people fill in, and
/// how often.
const LOOK_AT: usize = 100;
const LOOKS: usize = 5;
/// Most fields Zoho gives when asked for by name.
const MAX_NAMED: usize = 30;
/// Most combinations of values given.
const MAX_USED: usize = 500;
/// Longest value of a field.
pub const VALUE_LIMIT: usize = 100;
/// Zoho gives out ten access tokens per ten minutes, then none for ten.
const TOKEN_PAUSE: Duration = Duration::from_secs(600);
/// Get a new access token this long before the old one ends.
const TOKEN_MARGIN: Duration = Duration::from_secs(120);

/// Where the organization's Zoho data lives. Accounts and tokens of one
/// data center don't work in another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataCenter {
    /// United States.
    #[default]
    Us,
    /// Europe.
    Eu,
    /// India.
    In,
    /// Australia.
    Au,
    /// Canada.
    Ca,
    /// Japan.
    Jp,
    /// China.
    Cn,
    /// Saudi Arabia.
    Sa,
    /// Singapore.
    Sg,
    /// United Arab Emirates.
    Ae,
}

/// The two servers of a data center, without a final slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Servers {
    /// Gives out tokens.
    pub accounts: String,
    /// The Desk API.
    pub desk: String,
}

impl DataCenter {
    /// Its servers.
    pub fn servers(self) -> Servers {
        let domain = match self {
            Self::Us => "zoho.com",
            Self::Eu => "zoho.eu",
            Self::In => "zoho.in",
            Self::Au => "zoho.com.au",
            Self::Ca => "zohocloud.ca",
            Self::Jp => "zoho.jp",
            Self::Cn => "zoho.com.cn",
            Self::Sa => "zoho.sa",
            Self::Sg => "zoho.sg",
            Self::Ae => "zoho.ae",
        };
        Servers {
            accounts: format!("https://accounts.{domain}"),
            desk: format!("https://desk.{domain}"),
        }
    }
}

/// The Self Client.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    /// Client ID.
    pub id: String,
    /// Client secret.
    pub secret: SecretString,
}

fn open() -> String {
    "Open".to_owned()
}

fn closed() -> String {
    "Closed".to_owned()
}

/// Settings of the connection.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Data center.
    #[serde(default)]
    pub data_center: DataCenter,
    /// The Self Client.
    pub client: Client,
    /// From [`connect`].
    pub refresh_token: SecretString,
    /// Organization, for accounts that belong to several.
    #[serde(default)]
    pub organization: Option<String>,
    /// Email of the contact the tickets are filed under. Zoho needs one and
    /// makes it when it doesn't exist.
    pub contact_email: String,
    /// The status of an open ticket, if renamed.
    #[serde(default = "open")]
    pub open_status: String,
    /// The status of a closed ticket, if renamed.
    #[serde(default = "closed")]
    pub closed_status: String,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        let bad = |field, message: &str| {
            Err(Invalid {
                field,
                message: message.to_owned(),
            })
        };
        if let Some(org) = &self.organization
            && !is_id(org)
        {
            return bad("organization", "Choose an organization.");
        }
        let email = self.contact_email.trim();
        let fine = email
            .split_once('@')
            .is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.') && !domain.contains('@'))
            && !email.contains(char::is_whitespace);
        if !fine {
            return bad("contact_email", "Enter an email address.");
        }
        if self.open_status.trim().is_empty() {
            return bad("open_status", "Enter the name of the status.");
        }
        if self.closed_status.trim().is_empty() {
            return bad("closed_status", "Enter the name of the status.");
        }
        Ok(())
    }
}

/// Trades the Self Client's one-time code for a refresh token. The code
/// works once, for the few minutes chosen when it was made.
pub async fn connect(
    out: &Outbound,
    servers: &Servers,
    client: &Client,
    code: &SecretString,
) -> Result<SecretString, SendError> {
    let code = code.expose_secret().trim();
    let v = token_call(out, servers, client, ("code", code), "authorization_code").await?;
    v.get("refresh_token")
        .and_then(Value::as_str)
        .map(|t| SecretString::from(t.to_owned()))
        .ok_or_else(|| SendError::not_sent("Zoho gave no lasting token. Make a new code and try again."))
}

async fn token_call(
    out: &Outbound,
    servers: &Servers,
    client: &Client,
    (kind, value): (&str, &str),
    grant: &str,
) -> Result<Value, SendError> {
    let secret = client.secret.expose_secret().trim();
    // In the body, not in the address: addresses end up in proxy logs.
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", grant)
        .append_pair("client_id", client.id.trim())
        .append_pair("client_secret", secret)
        .append_pair(kind, value)
        .finish();
    let answer = out
        .call(Call {
            system: "Zoho's sign-in",
            method: Method::POST,
            url: address(&servers.accounts, &["oauth", "v2", "token"])?,
            headers: HeaderMap::new(),
            body: Some(("application/x-www-form-urlencoded", form.into_bytes())),
            secrets: vec![secret, value],
        })
        .await;
    let (status, body) = match answer {
        Ok(a) => (a.status, a.body),
        // Zoho explains some refusals with a 400, others with a 200.
        Err(e) if e.status == Some(400) => (400, e.answer.into_bytes()),
        Err(e) => return Err(e),
    };
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let error = v.get("error").and_then(Value::as_str);
    if error.is_none() && status == 200 {
        return Ok(v);
    }
    let (message, retry) = match error.unwrap_or_default() {
        "invalid_code" | "invalid_grant" if kind == "code" => (
            "Zoho did not accept the code. It works once and only for a few minutes: make a new one."
                .to_owned(),
            Retry::No,
        ),
        "invalid_code" | "invalid_grant" => (
            "Zoho no longer accepts Sentinel's sign-in. Connect Zoho Desk again.".to_owned(),
            Retry::No,
        ),
        "invalid_client" | "invalid_client_secret" => (
            "Zoho does not know this client. Check the client ID, the client secret and the data center."
                .to_owned(),
            Retry::No,
        ),
        "Access Denied" | "access_denied" => (
            "Zoho paused sign-ins after too many in a short time.".to_owned(),
            Retry::After(TOKEN_PAUSE),
        ),
        "" => ("Zoho's sign-in gave an unexpected answer.".to_owned(), Retry::Yes),
        other => (format!("Zoho refused the sign-in: {other}."), Retry::No),
    };
    Err(SendError {
        message,
        status: Some(status),
        // The answer can hold a token, so it stays out of the log.
        answer: String::new(),
        retry,
        maybe_done: false,
    })
}

struct Access {
    token: SecretString,
    until: Instant,
}

/// A change to a ticket. What is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    /// Severity of the problem, for the priority.
    pub severity: Option<Severity>,
    /// Id of the person to assign it to.
    pub assignee: Option<String>,
    /// Text for the Resolution field, plain text.
    pub resolution: Option<String>,
    /// Open again, or close.
    pub state: Option<NewState>,
}

/// The states Sentinel sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewState {
    /// Open, or open again.
    Open,
    /// Closed. The contact gets no email about it.
    Closed,
}

/// A connection to Zoho Desk. Keep one, so its access token is reused.
pub struct ZohoDesk {
    out: Outbound,
    servers: Servers,
    settings: Settings,
    access: Mutex<Option<Access>>,
}

impl std::fmt::Debug for ZohoDesk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZohoDesk")
            .field("servers", &self.servers)
            .finish_non_exhaustive()
    }
}

impl ZohoDesk {
    /// A connection with these settings. Nothing is sent yet.
    pub fn new(out: Outbound, settings: Settings) -> Self {
        let servers = settings.data_center.servers();
        Self::with_servers(out, settings, servers)
    }

    /// A connection to other servers, for tests.
    pub fn with_servers(out: Outbound, settings: Settings, servers: Servers) -> Self {
        Self {
            out: out.with_body_limit(ANSWER_LIMIT),
            servers,
            settings,
            access: Mutex::new(None),
        }
    }

    /// The organizations this account belongs to.
    pub async fn organizations(&self) -> Result<Vec<Choice>, SendError> {
        let v = self.request(Method::GET, &["organizations"], &[], None).await?;
        Ok(rows(&v)
            .filter_map(|r| choice(r, &["companyName", "portalName"]))
            .collect())
    }

    /// The departments that are in use.
    pub async fn departments(&self) -> Result<Vec<Choice>, SendError> {
        let all = self.all(&["departments"], &[("isEnabled", "true")]).await?;
        Ok(all.iter().filter_map(|r| choice(r, &["name"])).collect())
    }

    /// The people of a department who can be assigned a ticket.
    pub async fn agents(&self, department: &str) -> Result<Vec<Choice>, SendError> {
        id("department", department)?;
        let all = self
            .all(
                &["agents"],
                &[("departmentIds", department), ("status", "ACTIVE")],
            )
            .await?;
        Ok(all
            .iter()
            .filter_map(|r| {
                choice(r, &["name"]).or_else(|| {
                    let part = |k| r.get(k).and_then(Value::as_str).unwrap_or_default();
                    let name = format!("{} {}", part("firstName"), part("lastName"));
                    Some(Choice {
                        id: text_id(r.get("id")?)?,
                        name: name.trim().to_owned(),
                    })
                })
            })
            .collect())
    }

    /// The fields that people fill in on the tickets of a department, and
    /// with what, from its newest tickets.
    ///
    /// Zoho has lists of fields too, but they need another scope and leave
    /// out which values go together.
    pub async fn used_fields(&self, department: &str) -> Result<UsedFields, SendError> {
        id("department", department)?;
        // Whole tickets first: only they have the names people see.
        let first = self.newest(department, 0, None).await?;
        let layout = usual_layout(&first);
        let of_layout = |all: Vec<Value>| -> Vec<Value> {
            all.into_iter()
                .filter(|t| t.get("layoutId") == layout.as_ref())
                .collect()
        };
        let more = first.len() == LOOK_AT;
        let mut all = of_layout(first);
        let names = field_names(&all);
        if more && !names.is_empty() {
            let mut wanted: Vec<&str> = names.keys().map(String::as_str).take(MAX_NAMED).collect();
            wanted.push("layoutId");
            wanted.extend(SORTING.map(|(id, _)| id));
            let wanted = wanted.join(",");
            for look in 1..LOOKS {
                let found = self.newest(department, look * LOOK_AT, Some(&wanted)).await?;
                let last = found.len() < LOOK_AT;
                all.extend(of_layout(found));
                if last {
                    break;
                }
            }
        }
        Ok(used_fields(&all, &names))
    }

    async fn newest(
        &self,
        department: &str,
        from: usize,
        fields: Option<&str>,
    ) -> Result<Vec<Value>, SendError> {
        let (from, limit) = (from.to_string(), LOOK_AT.to_string());
        let mut query = vec![
            ("departmentId", department),
            ("sortBy", "-createdTime"),
            ("from", &from),
            ("limit", &limit),
        ];
        query.extend(fields.map(|f| ("fields", f)));
        let v = self
            .request(Method::GET, &["tickets", "search"], &query, None)
            .await?;
        Ok(rows(&v).cloned().collect())
    }

    /// Opens a ticket. After an error with `maybe_done`, look with
    /// [`ZohoDesk::opened_since`] before trying again.
    pub async fn open(&self, new: &NewTicket) -> Result<Ticket, SendError> {
        id("department", &new.route.department)?;
        let mut body = json!({
            "subject": subject(&new.subject),
            "description": html(&new.text, new.link.as_deref(), TEXT_LIMIT),
            "departmentId": new.route.department,
            "contact": { "lastName": "Sentinel", "email": self.settings.contact_email.trim() },
            "priority": priority(new.severity),
            "status": self.settings.open_status.trim(),
        });
        if let Some(a) = &new.route.assignee {
            id("assignee", a)?;
            body["assigneeId"] = json!(a);
        }
        for f in &new.route.fields {
            if !is_field(&f.id) {
                return Err(SendError::not_sent(format!(
                    "{:?} is not a field of a Zoho Desk ticket.",
                    f.id
                )));
            }
            if f.id.starts_with("cf_") {
                body["cf"][&f.id] = json!(f.value);
            } else {
                body[&f.id] = json!(f.value);
            }
        }
        let v = self.request(Method::POST, &["tickets"], &[], Some(&body)).await?;
        ticket(&v).ok_or_else(|| SendError {
            maybe_done: true,
            ..unexpected()
        })
    }

    /// The tickets with this subject opened in a department since a time
    /// (`2027-03-02T14:05:11.000Z`, both ends), newest first. Zoho's search
    /// runs a little behind, so a new ticket can take a minute to show.
    pub async fn opened_since(
        &self,
        department: &str,
        wanted: &str,
        (from, to): (&str, &str),
    ) -> Result<Vec<Ticket>, SendError> {
        id("department", department)?;
        let range = format!("{from},{to}");
        let query = [
            ("departmentId", department),
            ("createdTimeRange", &range),
            ("sortBy", "-createdTime"),
            ("limit", "100"),
        ];
        let v = self
            .request(Method::GET, &["tickets", "search"], &query, None)
            .await?;
        // Compared here: Zoho's own text search reads some characters as
        // wildcards.
        let wanted = subject(wanted);
        Ok(rows(&v)
            .filter_map(ticket)
            .filter(|t| t.subject.trim() == wanted)
            .collect())
    }

    /// Checks that Zoho still lets Sentinel in; quick while the access token
    /// is good.
    pub async fn check(&self) -> Result<(), SendError> {
        self.token(None).await.map(drop)
    }

    /// Reads a ticket.
    pub async fn get(&self, ticket_id: &str) -> Result<Ticket, SendError> {
        Ok(self.read(ticket_id).await?.0)
    }

    /// Reads a ticket, and what is written in its Resolution field.
    pub async fn read(&self, ticket_id: &str) -> Result<(Ticket, String), SendError> {
        id("ticket", ticket_id)?;
        let v = self
            .request(
                Method::GET,
                &["tickets", ticket_id],
                &[("include", "assignee")],
                None,
            )
            .await?;
        let resolution = v.get("resolution").and_then(Value::as_str).unwrap_or_default();
        Ok((ticket(&v).ok_or_else(unexpected)?, resolution_text(resolution)))
    }

    /// The newest comments of a ticket, at most 100, oldest first.
    pub async fn comments(&self, ticket_id: &str) -> Result<Vec<Comment>, SendError> {
        id("ticket", ticket_id)?;
        let query = [
            ("sortBy", "-commentedTime"),
            ("include", "plainText"),
            ("limit", "100"),
        ];
        let v = self
            .request(Method::GET, &["tickets", ticket_id, "comments"], &query, None)
            .await?;
        let mut all: Vec<Comment> = rows(&v).filter_map(comment).collect();
        all.reverse();
        Ok(all)
    }

    /// Adds an internal comment, which the contact doesn't see. The link
    /// goes below it.
    pub async fn comment(&self, ticket_id: &str, text: &str, link: Option<&str>) -> Result<(), SendError> {
        id("ticket", ticket_id)?;
        let body = json!({
            // Zoho shows a plain-text comment with `&quot;` for quotes.
            "content": html(text, link, COMMENT_LIMIT),
            "contentType": "html",
            "isPublic": false,
        });
        self.request(
            Method::POST,
            &["tickets", ticket_id, "comments"],
            &[],
            Some(&body),
        )
        .await
        .map(drop)
    }

    /// Changes a ticket. Doing it twice does no harm.
    pub async fn change(&self, ticket_id: &str, change: &Change) -> Result<Ticket, SendError> {
        id("ticket", ticket_id)?;
        let mut body = Map::new();
        if let Some(s) = change.severity {
            body.insert("priority".to_owned(), json!(priority(s)));
        }
        if let Some(a) = &change.assignee {
            id("assignee", a)?;
            body.insert("assigneeId".to_owned(), json!(a));
        }
        if let Some(r) = &change.resolution {
            // Text, unlike the others: Zoho shows tags as they are.
            body.insert("resolution".to_owned(), json!(shorten(r, TEXT_LIMIT)));
        }
        if let Some(s) = change.state {
            let name = match s {
                NewState::Open => &self.settings.open_status,
                NewState::Closed => &self.settings.closed_status,
            };
            body.insert("status".to_owned(), json!(name.trim()));
        }
        if body.is_empty() {
            return self.get(ticket_id).await;
        }
        let quiet: &[(&str, &str)] = match change.state {
            Some(NewState::Closed) => &[("disableClosureNotification", "true")],
            _ => &[],
        };
        let v = self
            .request(
                Method::PATCH,
                &["tickets", ticket_id],
                quiet,
                Some(&Value::Object(body)),
            )
            .await?;
        ticket(&v).ok_or_else(unexpected)
    }

    /// All pages of a list.
    async fn all(&self, path: &[&str], query: &[(&str, &str)]) -> Result<Vec<Value>, SendError> {
        let mut found = Vec::new();
        for page in 0..MAX_PAGES {
            let from = (page * PAGE).to_string();
            let limit = PAGE.to_string();
            let mut query = query.to_vec();
            query.extend([("from", from.as_str()), ("limit", limit.as_str())]);
            let v = self.request(Method::GET, path, &query, None).await?;
            let before = found.len();
            found.extend(rows(&v).cloned());
            if found.len() - before < PAGE {
                break;
            }
        }
        Ok(found)
    }

    /// One request, with one more try after a refused access token.
    async fn request(
        &self,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Value, SendError> {
        let mut url = address(&self.servers.desk, &[&["api", "v1"], path].concat())?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let token = self.token(None).await?;
        let answer = match self.once(&method, &url, body, &token).await {
            Err(e) if e.status == Some(401) => {
                let token = self.token(Some(&token)).await?;
                self.once(&method, &url, body, &token).await
            }
            other => other,
        }
        .map_err(explain)?;
        // "Nothing found" is an empty 204.
        if answer.body.is_empty() {
            return Ok(Value::Null);
        }
        match serde_json::from_slice(&answer.body) {
            Ok(v) => Ok(v),
            // Cut off, or not from Zoho: not the same as "nothing found".
            Err(_) if method == Method::GET => Err(unexpected()),
            // It was done, whatever the answer says.
            Err(_) => Ok(Value::Null),
        }
    }

    async fn once(
        &self,
        method: &Method,
        url: &Url,
        body: Option<&Value>,
        token: &SecretString,
    ) -> Result<Answer, SendError> {
        let token = token.expose_secret();
        let mut headers = HeaderMap::new();
        let mut auth =
            HeaderValue::from_str(&format!("Zoho-oauthtoken {token}")).map_err(|_| unexpected())?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);
        if let Some(org) = &self.settings.organization {
            headers.insert("orgId", HeaderValue::from_str(org).map_err(|_| unexpected())?);
        }
        self.out
            .call(Call {
                system: NAME,
                method: method.clone(),
                url: url.clone(),
                headers,
                body: body.map(|b| ("application/json", b.to_string().into_bytes())),
                secrets: vec![token],
            })
            .await
    }

    /// An access token that works, other than the `refused` one. The lock is
    /// held while a new one is fetched, so many requests at once fetch one.
    async fn token(&self, refused: Option<&SecretString>) -> Result<SecretString, SendError> {
        let mut access = self.access.lock().await;
        if let Some(a) = access.as_ref()
            && Instant::now() < a.until
            && refused.is_none_or(|r| r.expose_secret() != a.token.expose_secret())
        {
            return Ok(a.token.clone());
        }
        *access = None;
        let v = token_call(
            &self.out,
            &self.servers,
            &self.settings.client,
            (
                "refresh_token",
                self.settings.refresh_token.expose_secret().trim(),
            ),
            "refresh_token",
        )
        .await?;
        let token = v
            .get("access_token")
            .and_then(Value::as_str)
            .map(|t| SecretString::from(t.to_owned()))
            .ok_or_else(unexpected)?;
        let life = Duration::from_secs(v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600));
        *access = Some(Access {
            token: token.clone(),
            until: Instant::now() + life.saturating_sub(TOKEN_MARGIN),
        });
        Ok(token)
    }
}

fn unexpected() -> SendError {
    SendError::not_sent("Zoho Desk gave an unexpected answer.")
}

/// Zoho's error codes in words.
fn explain(mut e: SendError) -> SendError {
    let v: Value = serde_json::from_str(&e.answer).unwrap_or_default();
    match v.get("errorCode").and_then(Value::as_str).unwrap_or_default() {
        "SCOPE_MISMATCH" => {
            e.message =
                format!("The Zoho sign-in allows too little. Connect again with the scopes {SCOPES}.");
        }
        "OAUTH_ORG_MISMATCH" => {
            e.message = "The Zoho sign-in belongs to another organization.".to_owned();
        }
        "INVALID_DATA" | "UNPROCESSABLE_ENTITY" => {
            let fields = field_errors(&v);
            if !fields.is_empty() {
                e.message = format!("Zoho Desk did not accept: {}.", fields.join(", "));
            }
        }
        _ if e.status == Some(404) => {
            e.message = "Zoho Desk does not have this any more (404).".to_owned();
        }
        _ => {}
    }
    e
}

fn field_errors(v: &Value) -> Vec<&str> {
    v.get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.get("fieldName")?.as_str())
        .map(|f| f.trim_start_matches('/'))
        .collect()
}

/// The fields Zoho named when it refused a ticket (`assigneeId`,
/// `cf_type`); none when it named none.
pub fn refused_fields(e: &SendError) -> Vec<String> {
    let v: Value = serde_json::from_str(&e.answer).unwrap_or_default();
    field_errors(&v)
        .into_iter()
        .filter_map(|f| f.rsplit('/').next())
        .map(str::to_owned)
        .collect()
}

/// Whether this is a field of a ticket that Sentinel may fill in.
pub fn is_field(id: &str) -> bool {
    SORTING.iter().any(|(k, _)| *k == id)
        || (id.len() <= 100
            && id
                .strip_prefix("cf_")
                .is_some_and(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')))
}

/// The layout most tickets have. Others have other fields and values.
fn usual_layout(tickets: &[Value]) -> Option<Value> {
    let mut count: BTreeMap<String, (usize, &Value)> = BTreeMap::new();
    for l in tickets.iter().filter_map(|t| t.get("layoutId")) {
        count.entry(l.to_string()).or_insert((0, l)).0 += 1;
    }
    count
        .into_values()
        .max_by_key(|(n, _)| *n)
        .map(|(_, l)| l.clone())
}

/// What a ticket has in a field, if it is something to choose again.
fn value_of<'a>(ticket: &'a Value, field: &str) -> Option<&'a str> {
    let v = if field.starts_with("cf_") {
        ticket.get("cf")?.get(field)?
    } else {
        ticket.get(field)?
    };
    let text = v.as_str()?.trim();
    let b = text.as_bytes();
    let is_date = b.len() >= 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[7] == b'-';
    let fits = text.chars().count() <= VALUE_LIMIT && !text.contains(char::is_control);
    (!text.is_empty() && fits && !is_date).then_some(text)
}

/// The custom fields in use, and the names people see. A ticket has its
/// values once by id and once by name, so the two that always hold the same
/// belong together.
fn field_names(tickets: &[Value]) -> BTreeMap<String, String> {
    let keys = |part: &str| -> BTreeSet<&str> {
        tickets
            .iter()
            .filter_map(|t| t.get(part)?.as_object())
            .flat_map(|o| o.keys().map(String::as_str))
            .collect()
    };
    let column = |part: &str, key: &str| -> Vec<&Value> {
        tickets
            .iter()
            .map(|t| t.get(part).and_then(|o| o.get(key)).unwrap_or(&Value::Null))
            .collect()
    };
    let named: Vec<(&str, Vec<&Value>)> = keys("customFields")
        .into_iter()
        .map(|k| (k, column("customFields", k)))
        .collect();
    keys("cf")
        .into_iter()
        .filter(|id| is_field(id) && tickets.iter().any(|t| value_of(t, id).is_some()))
        .map(|id| {
            let values = column("cf", id);
            let mut same = named.iter().filter(|(_, v)| *v == values).map(|(k, _)| *k);
            let name = match (same.next(), same.next()) {
                (Some(one), None) => one.to_owned(),
                _ => id.trim_start_matches("cf_").replace('_', " "),
            };
            (id.to_owned(), name)
        })
        .collect()
}

fn used_fields(tickets: &[Value], names: &BTreeMap<String, String>) -> UsedFields {
    let filled = |id: &str| tickets.iter().filter(|t| value_of(t, id).is_some()).count();
    // Texts that never come twice are notes, not something to choose from.
    let repeats = |id: &str| {
        let mut seen = BTreeSet::new();
        tickets
            .iter()
            .filter_map(|t| value_of(t, id))
            .any(|v| !seen.insert(v))
    };
    let mut fields: Vec<(usize, Choice)> = names
        .iter()
        .filter(|(id, _)| repeats(id))
        .map(|(id, name)| (id.as_str(), name.as_str()))
        .chain(
            SORTING
                .into_iter()
                // The first is there on every desk, used or not.
                .filter(|(id, _)| *id == SORTING[0].0 || filled(id) > 0),
        )
        .map(|(id, name)| {
            let choice = Choice {
                id: id.to_owned(),
                name: name.to_owned(),
            };
            (filled(id), choice)
        })
        .collect();
    fields.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let fields: Vec<Choice> = fields.into_iter().map(|(_, c)| c).collect();
    let mut count: HashMap<Vec<String>, usize> = HashMap::new();
    for t in tickets {
        let row: Vec<String> = fields
            .iter()
            .map(|f| value_of(t, &f.id).unwrap_or_default().to_owned())
            .collect();
        if row.iter().any(|v| !v.is_empty()) {
            *count.entry(row).or_default() += 1;
        }
    }
    let mut used: Vec<(Vec<String>, usize)> = count.into_iter().collect();
    used.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    used.truncate(MAX_USED);
    UsedFields {
        fields,
        used: used.into_iter().map(|(row, _)| row).collect(),
    }
}

/// `base` plus path parts, each escaped.
fn address(base: &str, parts: &[&str]) -> Result<Url, SendError> {
    let mut url = sentinel_notify::outbound::parse_url("url", base, true)?;
    url.path_segments_mut()
        .map_err(|()| unexpected())?
        .pop_if_empty()
        .extend(parts);
    Ok(url)
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit())
}

fn id(what: &str, text: &str) -> Result<(), SendError> {
    if is_id(text) {
        Ok(())
    } else {
        Err(SendError::not_sent(format!(
            "{text:?} is not the id of a Zoho Desk {what}."
        )))
    }
}

/// Ids are texts in most answers and numbers in some.
fn text_id(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if is_id(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()).filter(|s| is_id(s)),
        _ => None,
    }
}

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.get("data").and_then(Value::as_array).into_iter().flatten()
}

fn choice(v: &Value, names: &[&str]) -> Option<Choice> {
    Some(Choice {
        id: text_id(v.get("id")?)?,
        name: names
            .iter()
            .find_map(|k| v.get(k)?.as_str().filter(|s| !s.trim().is_empty()))?
            .to_owned(),
    })
}

fn ticket(v: &Value) -> Option<Ticket> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let status = text("status").unwrap_or_default();
    let state = match text("statusType").as_deref() {
        Some("Closed") => State::Closed,
        Some("On Hold") => State::OnHold,
        Some(_) => State::Open,
        None if status == "Closed" => State::Closed,
        None => State::Open,
    };
    Some(Ticket {
        id: text_id(v.get("id")?)?,
        number: v.get("ticketNumber").and_then(text_id).unwrap_or_default(),
        // Shown as a link in Sentinel, so nothing but https.
        url: text("webUrl").filter(|u| u.starts_with("https://")),
        subject: text("subject").unwrap_or_default(),
        status,
        state,
        assignee: v.get("assignee").and_then(person),
        resolved: text("resolution").is_some_and(|r| !resolution_text(&r).is_empty()),
        comments: v
            .get("commentCount")
            .and_then(|n| n.as_i64().or_else(|| n.as_str()?.parse().ok())),
    })
}

/// The name of a person in an answer.
fn person(v: &Value) -> Option<String> {
    let part = |k| v.get(k).and_then(Value::as_str).unwrap_or_default().trim();
    let whole = format!("{} {}", part("firstName"), part("lastName"));
    [part("name"), whole.trim(), part("email")]
        .into_iter()
        .find(|n| !n.is_empty())
        .map(str::to_owned)
}

fn comment(v: &Value) -> Option<Comment> {
    let content = v.get("content")?.as_str()?;
    let html = v.get("contentType").and_then(Value::as_str) != Some("plainText");
    let text = match v.get("plainText").and_then(Value::as_str) {
        Some(t) if !t.trim().is_empty() => t.trim().to_owned(),
        _ if html => plain(content),
        _ => content.trim().to_owned(),
    };
    Some(Comment {
        id: text_id(v.get("id")?)?,
        author: v.get("commenter").and_then(person).unwrap_or_default(),
        text,
    })
}

/// The text of a piece of Zoho's HTML. It is only shown as text, so this
/// need not be exact, and what is left of a strange tag does no harm.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        let Some((tag, next)) = after.split_once('>') else {
            rest = "";
            break;
        };
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let ends = matches!(name.as_str(), "div" | "p" | "li" | "tr") && tag.starts_with('/');
        if (name == "br" || ends) && !out.is_empty() {
            out.push('\n');
        }
        rest = next;
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// A resolution as text, which it is at Zoho; only what other programs (and
/// earlier versions of this one) put there can have tags.
fn resolution_text(r: &str) -> String {
    if r.contains("<br") || r.contains("</") {
        plain(r)
    } else {
        r.trim().to_owned()
    }
}

fn priority(s: Severity) -> &'static str {
    match s {
        Severity::Disaster | Severity::High => "High",
        Severity::Average | Severity::Warning => "Medium",
        Severity::Info => "Low",
    }
}

fn subject(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    shorten(&one_line, SUBJECT_LIMIT)
}

fn shorten(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(max - 3);
    format!("{}...", text[..end].trim_end())
}

/// Plain text as the HTML Zoho keeps, with nothing in it but line breaks and
/// the link to the problem.
fn html(text: &str, link: Option<&str>, limit: usize) -> String {
    let link = link.map_or_else(String::new, |l| {
        let l = escape(l).replace('"', "&quot;");
        format!(r#"<br><br><a href="{l}">{l}</a>"#)
    });
    let room = limit - link.len().min(limit);
    let mut take = text.len().min(room);
    loop {
        let body = escape(&shorten(text, take.max(3)))
            .replace("\r\n", "\n")
            .replace('\n', "<br>");
        // Escaping makes text longer: shorten until it fits.
        if body.len() <= room || take <= 3 {
            return body + &link;
        }
        take = take * 3 / 4;
    }
}

/// For text between tags. Quotes stay: they do no harm there, and Zoho has
/// shown `&quot;` as it is.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_hold_no_markup_of_others() {
        assert_eq!(
            html(
                "a <script>\n\"b\" & c",
                Some("https://sentinel.example.org/p/1?a=1&b=2"),
                TEXT_LIMIT
            ),
            "a &lt;script&gt;<br>\"b\" &amp; c<br><br>\
             <a href=\"https://sentinel.example.org/p/1?a=1&amp;b=2\">\
             https://sentinel.example.org/p/1?a=1&amp;b=2</a>"
        );
        let long = html(
            &"<é".repeat(60_000),
            Some("https://sentinel.example.org/p/1"),
            TEXT_LIMIT,
        );
        assert!(
            long.len() <= TEXT_LIMIT && long.ends_with("</a>"),
            "{}",
            long.len()
        );
    }

    #[test]
    fn text_comes_out_of_html() {
        assert_eq!(
            plain("<div>New <b>power</b> supply</div><div>&lt;2 A&gt;&nbsp;&amp; ok<br></div>"),
            "New power supply\n<2 A> & ok"
        );
        assert_eq!(plain("<div><br></div>"), "");
        assert_eq!(plain("a <broken"), "a");
        assert_eq!(
            resolution_text(" Fuse <5 A\nand R&amp;D\n"),
            "Fuse <5 A\nand R&amp;D",
            "what a person typed stays"
        );
        assert_eq!(resolution_text("Report<br><br>&lt;2 A"), "Report\n\n<2 A");
        assert_eq!(resolution_text("<div><br></div>"), "");
        let c = comment(
            &json!({"id": "5", "content": "<div>Hi</div>", "contentType": "html",
            "commenter": {"firstName": "Dana", "lastName": "Lee"}}),
        );
        assert_eq!(
            c,
            Some(Comment {
                id: "5".to_owned(),
                author: "Dana Lee".to_owned(),
                text: "Hi".to_owned()
            })
        );
    }

    #[test]
    fn subjects_are_one_short_line() {
        assert_eq!(subject(" a\n b "), "a b");
        let s = subject(&"é".repeat(300));
        assert!(s.len() <= SUBJECT_LIMIT && s.ends_with("..."));
    }

    #[test]
    fn tickets_are_read_with_text_or_number_ids() {
        let t = ticket(&json!({ "id": 12, "ticketNumber": "101", "status": "Waiting",
            "statusType": "On Hold", "assigneeId": null, "webUrl": "javascript:alert(1)" }));
        assert_eq!(
            t,
            Some(Ticket {
                id: "12".to_owned(),
                number: "101".to_owned(),
                url: None,
                subject: String::new(),
                status: "Waiting".to_owned(),
                state: State::OnHold,
                assignee: None,
                resolved: false,
                comments: None,
            })
        );
        assert_eq!(ticket(&json!({ "id": "../x" })), None);
    }
}
