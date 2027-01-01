//! Hosts: one model for everything Sentinel watches (switches, servers,
//! UPSes, websites, ...). A host lives in one folder, has a check mode
//! (how Sentinel decides it is up), a primary address, more addresses and
//! a DNS name, Markdown notes and links, and a state: enabled, disabled
//! (not checked) or paused (kept, problems closed, paused time left out of
//! availability). Settings can be overridden on a host (the "host" layer
//! of [`crate::folders::resolve`]). Every change is recorded with
//! `record_change`. Developer notes: `v2/docs/dev/hosts.md`; user-facing:
//! `v2/help/hosts.md`.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use ipnet::IpNet;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::folders;
use sentinel_store::hosts::{self, Host, HostFields, NAME_TAKEN};
use sentinel_store::problems::{self, ProblemKey};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::folders::{EffectiveSetting, FolderError, FolderView};
use crate::repoint::Repoint;
use crate::services::{ServiceError, ServiceInput, ServiceView, Services};
use crate::triggers::{TriggerError, Triggers};

/// The setting with the host's own web page.
const WEB_LINK: &str = "web.link";

/// Most extra addresses on a host.
pub const MAX_ADDRESSES: usize = 32;
/// Most services added together with a host.
pub const MAX_NEW_SERVICES: usize = 200;
/// Most links on a host.
pub const MAX_LINKS: usize = 20;

/// What a host is. It decides what its page offers, not what can be
/// checked. Keep in step with `hosts_kind` in the migrations and with
/// `web/src/host/kinds.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    /// Anything on the network with an address (the default).
    #[default]
    Device,
    /// A switch, router, firewall or access point that is read over SNMP.
    Network,
    /// A UPS or another power device.
    Ups,
    /// A printer.
    Printer,
    /// A website.
    Website,
    /// A registered domain name.
    Domain,
    /// A TLS certificate.
    Certificate,
    /// A program on a TCP port.
    Port,
    /// A DNS record.
    Dns,
    /// A backup or scheduled job that reports in.
    Job,
}

impl HostKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Network => "network",
            Self::Ups => "ups",
            Self::Printer => "printer",
            Self::Website => "website",
            Self::Domain => "domain",
            Self::Certificate => "certificate",
            Self::Port => "port",
            Self::Dns => "dns",
            Self::Job => "job",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "network" => Self::Network,
            "ups" => Self::Ups,
            "printer" => Self::Printer,
            "website" => Self::Website,
            "domain" => Self::Domain,
            "certificate" => Self::Certificate,
            "port" => Self::Port,
            "dns" => Self::Dns,
            "job" => Self::Job,
            _ => Self::Device,
        }
    }
}

/// What a host of this kind is called in a list, where it has no Role.
pub(crate) fn kind_name(kind: &str) -> &'static str {
    match HostKind::parse(kind) {
        HostKind::Device => "Device",
        HostKind::Network => "Network device",
        HostKind::Ups => "UPS",
        HostKind::Printer => "Printer",
        HostKind::Website => "Website",
        HostKind::Domain => "Domain name",
        HostKind::Certificate => "Certificate",
        HostKind::Port => "Port",
        HostKind::Dns => "DNS record",
        HostKind::Job => "Job",
    }
}

/// How Sentinel decides a host is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckMode {
    /// Ping (the default).
    #[default]
    Icmp,
    /// The Sentinel agent's heartbeat (the agent arrives in phase 5).
    Agent,
    /// A TCP connection to `check_port`.
    Tcp,
    /// No host check: the host is only a holder for services, such as a
    /// website.
    None,
    /// Sentinel's own host: the server reports on itself
    /// ([`crate::health`]). Cannot be chosen for another host.
    #[serde(rename = "self")]
    SelfCheck,
}

impl CheckMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Icmp => "icmp",
            Self::Agent => "agent",
            Self::Tcp => "tcp",
            Self::None => "none",
            Self::SelfCheck => "self",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "agent" => Self::Agent,
            "tcp" => Self::Tcp,
            "none" => Self::None,
            "self" => Self::SelfCheck,
            _ => Self::Icmp,
        }
    }

    /// Whether the check reaches the host over the network.
    fn needs_target(self) -> bool {
        matches!(self, Self::Icmp | Self::Tcp)
    }
}

/// Which of the host's address and DNS name the host check uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckTarget {
    /// The primary address.
    Address,
    /// The DNS name, resolved at each check.
    DnsName,
}

impl CheckTarget {
    fn as_str(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::DnsName => "dns_name",
        }
    }
}

/// Whether a host is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HostState {
    /// Checked and alerted on.
    Enabled,
    /// Not checked; nothing is recorded.
    Disabled,
    /// Kept but quiet: its problems are closed and paused time does not
    /// count against availability.
    Paused,
}

impl HostState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Paused => "paused",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "disabled" => Self::Disabled,
            "paused" => Self::Paused,
            _ => Self::Enabled,
        }
    }
}

/// A link on a host (vendor portal, runbook, another tool's page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Link {
    /// Text shown (defaults to the address's host name).
    #[serde(default)]
    pub title: String,
    /// An `http` or `https` address.
    pub url: String,
}

/// Why a host change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// No such host.
    #[error("The host was not found.")]
    NotFound,
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// A new host's services are wrong (`services.<n>.<field>` -> message).
    #[error("Some fields need attention.")]
    Services(crate::probes::ParamErrors),
    /// A service could not be added for another reason.
    #[error("A service could not be added: {0}")]
    Service(String),
    /// Another host has this name.
    #[error("Another host already has this name.")]
    NameTaken,
    /// Not an inherited setting.
    #[error("There is no setting named {0}.")]
    UnknownSetting(String),
    /// The caller's roles do not reach the host as it would be.
    #[error("Your roles do not let you add this host: it would not be in a host group you may edit.")]
    NotYours,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<crate::tags::TagError> for HostError {
    fn from(e: crate::tags::TagError) -> Self {
        match e {
            crate::tags::TagError::Store(e) => Self::Store(e),
            _ => Self::NotFound,
        }
    }
}

impl From<sqlx::Error> for HostError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl From<FolderError> for HostError {
    fn from(e: FolderError) -> Self {
        match e {
            FolderError::Invalid(f, m) => Self::Invalid(f, m),
            FolderError::UnknownSetting(k) => Self::UnknownSetting(k),
            FolderError::Store(e) => Self::Store(e),
            other => Self::Invalid("value", other.to_string()),
        }
    }
}

fn invalid(field: &'static str, msg: &str) -> HostError {
    HostError::Invalid(field, msg.to_owned())
}

fn not_sentinel() -> HostError {
    invalid(
        "check_mode",
        "Only Sentinel's own host can use this check. Choose another one.",
    )
}

/// A host as given by a person (create or update).
#[derive(Debug, Clone, Default)]
pub struct HostInput {
    /// Name (unique, any case).
    pub name: String,
    /// What it is; `None` keeps what it was, or makes a device.
    pub kind: Option<HostKind>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Primary address.
    pub address: Option<String>,
    /// More addresses.
    pub addresses: Vec<String>,
    /// Check mode.
    pub check_mode: CheckMode,
    /// Port, for TCP.
    pub check_port: Option<u16>,
    /// Address or DNS name; `None` picks the address when there is one.
    pub check_target: Option<CheckTarget>,
    /// Notes (Markdown).
    pub notes: String,
    /// Links.
    pub links: Vec<Link>,
}

/// What a clone gets of its own (Clone host).
#[derive(Debug, Clone, Default)]
pub struct CloneInput {
    /// Name (unique, any case).
    pub name: String,
    /// Primary address.
    pub address: Option<String>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Folder; the source's folder when `None`.
    pub folder_id: Option<i64>,
}

/// A host as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct HostView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is.
    pub kind: HostKind,
    /// The folder it lives in.
    pub folder_id: i64,
    /// That folder's path, without "All hosts" (`["HQ", "Server room"]`).
    pub folder_path: Vec<String>,
    /// The site it is at, if its folder is in one.
    pub site_id: Option<i64>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Primary address.
    pub address: Option<String>,
    /// More addresses.
    pub addresses: Vec<String>,
    /// How Sentinel decides the host is up.
    pub check_mode: CheckMode,
    /// Port, for TCP.
    pub check_port: Option<u16>,
    /// What the host check reaches.
    pub check_target: CheckTarget,
    /// Notes (Markdown).
    pub notes: String,
    /// Notes as sanitized HTML, ready to show.
    pub notes_html: String,
    /// Links.
    pub links: Vec<Link>,
    /// Enabled, disabled or paused.
    pub state: HostState,
    /// Why it was disabled or paused.
    pub state_note: String,
    /// When the state last changed (RFC 3339, UTC).
    pub state_since: String,
    /// The host's own web page (from the `web.link` setting), opened in a
    /// new browser tab straight from the person's computer; none when the
    /// setting is empty or the host has no address.
    pub web_link: Option<String>,
}

/// A paused period.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PauseView {
    /// Start (RFC 3339, UTC).
    pub started_at: String,
    /// End; none while still paused.
    pub ended_at: Option<String>,
    /// Why.
    pub note: String,
}

/// Which hosts to list.
#[derive(Debug, Clone, Default)]
pub struct HostFilter {
    /// Only hosts in this folder ...
    pub folder_id: Option<i64>,
    /// ... and its subfolders.
    pub subfolders: bool,
    /// Text in the name, DNS name or an address (any case).
    pub search: Option<String>,
    /// Only hosts in this state.
    pub state: Option<HostState>,
}

fn addr(n: &IpNet) -> String {
    n.addr().to_string()
}

fn view(h: &Host, folders: &HashMap<i64, FolderView>) -> HostView {
    let folder = folders.get(&h.folder_id);
    HostView {
        id: h.id,
        name: h.name.clone(),
        kind: HostKind::parse(&h.kind),
        folder_id: h.folder_id,
        folder_path: folder.map(|f| f.path.clone()).unwrap_or_default(),
        site_id: folder.and_then(|f| f.site_id),
        dns_name: h.dns_name.clone(),
        address: h.address.as_ref().map(addr),
        addresses: h.addresses.iter().map(addr).collect(),
        check_mode: CheckMode::parse(&h.check_mode),
        check_port: h.check_port.and_then(|p| u16::try_from(p).ok()),
        check_target: if h.check_target == "dns_name" {
            CheckTarget::DnsName
        } else {
            CheckTarget::Address
        },
        notes: h.notes.clone(),
        notes_html: crate::markdown::render(&h.notes),
        links: serde_json::from_value(h.links.clone()).unwrap_or_default(),
        state: HostState::parse(&h.state),
        state_note: h.state_note.clone(),
        state_since: h.state_since.clone(),
        web_link: None,
    }
}

/// Fills in `web_link` on views.
async fn add_web_links(conn: &mut sqlx::PgConnection, views: &mut [HostView]) -> Result<(), HostError> {
    if views.is_empty() {
        return Ok(());
    }
    let eval = crate::rules::Evaluator::load(conn).await?;
    let hosts: Vec<_> = views
        .iter()
        .map(|v| (v.id, v.address.clone(), v.dns_name.clone()))
        .collect();
    let mut links = crate::rules::web_links(&eval, &hosts);
    for v in views {
        v.web_link = links.remove(&v.id);
    }
    Ok(())
}

/// Checked fields, ready to store.
#[derive(Debug)]
struct Checked {
    name: String,
    kind: HostKind,
    dns_name: Option<String>,
    address: Option<IpNet>,
    addresses: Vec<IpNet>,
    check_mode: CheckMode,
    check_port: Option<i32>,
    check_target: CheckTarget,
    notes: String,
    links: Value,
}

impl Checked {
    fn fields(&self) -> HostFields<'_> {
        HostFields {
            name: &self.name,
            kind: self.kind.as_str(),
            dns_name: self.dns_name.as_deref(),
            address: self.address,
            addresses: &self.addresses,
            check_mode: self.check_mode.as_str(),
            check_port: self.check_port,
            check_target: self.check_target.as_str(),
            notes: &self.notes,
            links: &self.links,
        }
    }
}

/// What a new host starts with.
enum With<'a> {
    Nothing,
    /// Nothing, and many more hosts are to come: spares looking up what
    /// only its page shows.
    Many,
    /// These services, and the credential that its device accepts (Add host).
    New(&'a Services, &'a [ServiceInput], Option<i64>),
    /// All that another host has (Clone host).
    Copy(&'a Services, &'a HostView, &'a Repoint),
}

/// Adds a new host's services; tries them all, so that every mistake is
/// reported at once.
async fn add_services(
    tx: &mut sqlx::PgConnection,
    maker: &Services,
    host_id: i64,
    inputs: &[ServiceInput],
    actor: &Actor,
    origin: &Origin,
) -> Result<Vec<ServiceView>, HostError> {
    if inputs.len() > MAX_NEW_SERVICES {
        return Err(invalid(
            "services",
            "At most 200 services can be added with a host.",
        ));
    }
    let mut made = Vec::new();
    let mut errors = crate::probes::ParamErrors::new();
    let mut names = std::collections::HashSet::new();
    for (n, input) in inputs.iter().enumerate() {
        // Told apart here: a unique violation would end the transaction.
        if !names.insert(input.name.trim().to_lowercase()) {
            errors.insert(
                format!("services.{n}.name"),
                "Another service here has this name.".to_owned(),
            );
            continue;
        }
        match maker.create_in(&mut *tx, host_id, input, actor, origin).await {
            Ok(view) => made.push(view),
            Err(ServiceError::Invalid(fields)) => {
                errors.extend(fields.into_iter().map(|(k, v)| (format!("services.{n}.{k}"), v)));
            }
            Err(ServiceError::Store(e)) => return Err(e.into()),
            Err(e) => return Err(HostError::Service(e.to_string())),
        }
    }
    if errors.is_empty() {
        Ok(made)
    } else {
        Err(HostError::Services(errors))
    }
}

fn parse_ip(field: &'static str, text: &str) -> Result<IpNet, HostError> {
    let text = text.trim();
    text.parse::<IpAddr>().map(IpNet::from).map_err(|_| {
        HostError::Invalid(
            field,
            format!("{text} is not an IP address; write it like 10.20.1.5 or 2001:db8::5."),
        )
    })
}

/// A DNS name, lower case without a trailing dot, or `None` when empty.
pub(crate) fn dns_name(text: Option<&str>) -> Result<Option<String>, HostError> {
    let Some(name) = text.map(str::trim).map(|t| t.trim_end_matches('.')) else {
        return Ok(None);
    };
    if name.is_empty() {
        return Ok(None);
    }
    let name = name.to_ascii_lowercase();
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if name.len() > 253 || !name.split('.').all(label_ok) {
        return Err(invalid(
            "dns_name",
            "That is not a DNS name; write it like core-sw-01.example.org.",
        ));
    }
    Ok(Some(name))
}

fn check_links(links: &[Link]) -> Result<Vec<Link>, HostError> {
    if links.len() > MAX_LINKS {
        return Err(invalid("links", "A host can have at most 20 links."));
    }
    links
        .iter()
        .map(|l| {
            let text = l.url.trim();
            let url = url::Url::parse(text)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
                .filter(|_| text.len() <= 2048)
                .ok_or_else(|| {
                    HostError::Invalid(
                        "links",
                        format!("{text} is not a web address; start it with https://."),
                    )
                })?;
            let title = match l.title.trim() {
                "" => url.host_str().unwrap_or_default().to_owned(),
                t => t.to_owned(),
            };
            if title.chars().count() > 128 || title.chars().any(char::is_control) {
                return Err(invalid("links", "Use at most 128 characters for a link's title."));
            }
            Ok(Link {
                title,
                url: url.to_string(),
            })
        })
        .collect()
}

fn check(input: &HostInput) -> Result<Checked, HostError> {
    let name = input.name.trim().to_owned();
    let n = name.chars().count();
    if n == 0 || n > 128 || name.chars().any(char::is_control) {
        return Err(invalid("name", "Use 1 to 128 characters for the name."));
    }
    let dns_name = dns_name(input.dns_name.as_deref())?;
    let address = match input.address.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(a) => Some(parse_ip("address", a)?),
    };
    if input.addresses.len() > MAX_ADDRESSES {
        return Err(invalid("addresses", "A host can have at most 32 more addresses."));
    }
    let mut addresses = Vec::with_capacity(input.addresses.len());
    for a in input.addresses.iter().filter(|a| !a.trim().is_empty()) {
        let ip = parse_ip("addresses", a)?;
        if Some(ip) != address && !addresses.contains(&ip) {
            addresses.push(ip);
        }
    }
    let mode = input.check_mode;
    let check_port = match (mode, input.check_port) {
        (CheckMode::Tcp, Some(p)) if p > 0 => Some(i32::from(p)),
        (CheckMode::Tcp, _) => {
            return Err(invalid(
                "check_port",
                "Give the port (1 to 65535) for the TCP check.",
            ));
        }
        _ => None,
    };
    let check_target = input
        .check_target
        .unwrap_or(if address.is_none() && dns_name.is_some() {
            CheckTarget::DnsName
        } else {
            CheckTarget::Address
        });
    if mode.needs_target() {
        match check_target {
            CheckTarget::Address if address.is_none() => {
                return Err(invalid(
                    "address",
                    "Give an address to check, or choose the check mode None.",
                ));
            }
            CheckTarget::DnsName if dns_name.is_none() => {
                return Err(invalid(
                    "dns_name",
                    "Give a DNS name to check, or check the address instead.",
                ));
            }
            _ => {}
        }
    }
    if input.notes.chars().count() > 20_000 {
        return Err(invalid("notes", "Notes can be at most 20,000 characters."));
    }
    let links = check_links(&input.links)?;
    Ok(Checked {
        name,
        kind: input.kind.unwrap_or_default(),
        dns_name,
        address,
        addresses,
        check_mode: mode,
        check_port,
        check_target,
        notes: input.notes.clone(),
        links: json!(links),
    })
}

/// The host, if it exists and is in scope. Hosts out of scope are "not
/// found", so their existence does not leak.
/// Why a host could not be made, as far as can be told without looking at
/// the others.
pub(crate) fn problem(input: &HostInput) -> Option<String> {
    check(input).err().map(|e| e.to_string())
}

fn in_scope(scope: &Scope, host: Option<Host>) -> Result<Host, HostError> {
    host.filter(|h| scope.sees_folder(h.folder_id))
        .ok_or(HostError::NotFound)
}

fn name_taken(e: StoreError) -> HostError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        HostError::NameTaken
    } else {
        e.into()
    }
}

fn state_note(note: &str) -> Result<String, HostError> {
    let note = note.trim();
    if note.chars().count() > 500 || note.chars().any(|c| c.is_control() && c != '\n') {
        return Err(invalid("note", "Use at most 500 characters for the note."));
    }
    Ok(note.to_owned())
}

async fn folder_views(conn: &mut sqlx::PgConnection) -> Result<HashMap<i64, FolderView>, HostError> {
    let all = folders::list(conn).await?;
    Ok(crate::folders::views(&all)
        .into_iter()
        .map(|v| (v.id, v))
        .collect())
}

/// The host service.
#[derive(Debug, Clone)]
pub struct Hosts {
    store: Store,
}

impl Hosts {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    async fn view(&self, conn: &mut sqlx::PgConnection, id: i64) -> Result<HostView, HostError> {
        let host = hosts::get(conn, id, false).await?.ok_or(HostError::NotFound)?;
        let mut v = [view(&host, &folder_views(conn).await?)];
        add_web_links(conn, &mut v).await?;
        let [v] = v;
        Ok(v)
    }

    /// Hosts matching the filter, by name.
    pub async fn list(&self, scope: &Scope, filter: &HostFilter) -> Result<Vec<HostView>, HostError> {
        let mut conn = self.store.pool().acquire().await?;
        let folders = folder_views(&mut conn).await?;
        let in_folders: Option<HashSet<i64>> = filter.folder_id.map(|top| {
            folders
                .values()
                .filter(|f| {
                    f.id == top
                        || (filter.subfolders && {
                            // Walk up; bounded by the folder count.
                            let mut cur = f.parent_id;
                            let mut found = false;
                            for _ in 0..folders.len() {
                                match cur {
                                    Some(p) if p == top => {
                                        found = true;
                                        break;
                                    }
                                    Some(p) => cur = folders.get(&p).and_then(|f| f.parent_id),
                                    None => break,
                                }
                            }
                            found
                        })
                })
                .map(|f| f.id)
                .collect()
        });
        let needle = filter
            .search
            .as_deref()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());
        let mut out: Vec<HostView> = hosts::list(&mut conn)
            .await?
            .iter()
            .filter(|h| scope.sees_folder(h.folder_id))
            .filter(|h| in_folders.as_ref().is_none_or(|set| set.contains(&h.folder_id)))
            .filter(|h| filter.state.is_none_or(|s| s.as_str() == h.state))
            .map(|h| view(h, &folders))
            .filter(|v| {
                needle.as_deref().is_none_or(|n| {
                    v.name.to_lowercase().contains(n)
                        || v.dns_name.as_deref().is_some_and(|d| d.contains(n))
                        || v.address.as_deref().is_some_and(|a| a.contains(n))
                        || v.addresses.iter().any(|a| a.contains(n))
                })
            })
            .collect();
        add_web_links(&mut conn, &mut out).await?;
        Ok(out)
    }

    /// One host.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<HostView, HostError> {
        let mut conn = self.store.pool().acquire().await?;
        in_scope(scope, hosts::get(&mut conn, id, false).await?)?;
        self.view(&mut conn, id).await
    }

    /// Creates a host in a folder.
    /// `access` is the caller's: unless they may edit inventory
    /// everywhere, the new host must land in a host group they may edit
    /// (checked after its tags are filled in, before commit).
    pub async fn create(
        &self,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostView, HostError> {
        self.create_from(access, folder_id, input, With::Nothing, actor, origin)
            .await
            .map(|(host, _)| host)
    }

    /// [`Hosts::create`] with its services, all or nothing (Add host).
    /// Every wrong service is reported at once.
    pub async fn create_with_services(
        &self,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        (services, credential): ((&Services, &[ServiceInput]), Option<i64>),
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(HostView, Vec<ServiceView>), HostError> {
        let with = With::New(services.0, services.1, credential);
        self.create_from(access, folder_id, input, with, actor, origin)
            .await
    }

    /// [`Hosts::create_with_services`] inside a transaction (add several).
    pub(crate) async fn create_with_services_in(
        &self,
        tx: &mut sqlx::PgConnection,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        (services, credential): ((&Services, &[ServiceInput]), Option<i64>),
        (actor, origin): (&Actor, &Origin),
    ) -> Result<(HostView, Vec<ServiceView>), HostError> {
        let with = With::New(services.0, services.1, credential);
        self.create_with(tx, access, folder_id, input, with, actor, origin)
            .await
    }

    /// Clone host: a new host with another host's check mode, notes,
    /// links, what people set on it (settings overridden on the host, its
    /// own tags and labels), services and triggers. The clone gets its own
    /// name and address, no extra addresses, starts enabled, and lands in
    /// `folder_id` (the source's folder when `None`). What named the source
    /// names the clone. Checked like [`Hosts::create`]; returns the new
    /// services too (a push check's address is only there).
    pub async fn clone_host(
        &self,
        access: &crate::access::Access,
        source_id: i64,
        clone: &CloneInput,
        services: &Services,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(HostView, Vec<ServiceView>), HostError> {
        let source = self.get(&access.scope, source_id).await?;
        let address = clone.address.clone().filter(|a| !a.trim().is_empty());
        let dns_name = clone.dns_name.clone().filter(|d| !d.trim().is_empty());
        // Keep the source's check target when the clone has one to use.
        let check_target = match source.check_target {
            CheckTarget::Address if address.is_some() => Some(CheckTarget::Address),
            CheckTarget::DnsName if dns_name.is_some() => Some(CheckTarget::DnsName),
            _ => None,
        };
        // Its checks would have nothing to reach.
        if address.is_none() && dns_name.is_none() && (source.address.is_some() || source.dns_name.is_some())
        {
            return Err(invalid(
                "address",
                "Give an address or a DNS name, so that its checks have something to reach.",
            ));
        }
        let repoint = Repoint::new(
            &source.name,
            source.address.iter().chain(&source.addresses).map(String::as_str),
            source.dns_name.as_deref(),
            address.as_deref(),
            dns_name.as_deref(),
        );
        let input = HostInput {
            name: clone.name.clone(),
            kind: Some(source.kind),
            dns_name,
            address,
            addresses: Vec::new(),
            // A copy of Sentinel's own host is not Sentinel.
            check_mode: match source.check_mode {
                CheckMode::SelfCheck => CheckMode::None,
                mode => mode,
            },
            check_port: source.check_port,
            check_target,
            notes: source.notes.clone(),
            links: source
                .links
                .iter()
                .map(|l| Link {
                    title: l.title.clone(),
                    url: repoint.url(&l.url).unwrap_or_else(|| l.url.clone()),
                })
                .collect(),
        };
        let folder_id = clone.folder_id.unwrap_or(source.folder_id);
        let with = With::Copy(services, &source, &repoint);
        self.create_from(access, folder_id, &input, with, actor, origin)
            .await
    }

    async fn create_from(
        &self,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        with: With<'_>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(HostView, Vec<ServiceView>), HostError> {
        let mut tx = self.store.pool().begin().await?;
        let made = self
            .create_with(&mut tx, access, folder_id, input, with, actor, origin)
            .await?;
        tx.commit().await?;
        Ok(made)
    }

    /// [`Hosts::create`] inside a transaction (Nagios import). Everything
    /// about the host is checked as for a host made by hand.
    pub(crate) async fn create_in(
        &self,
        tx: &mut sqlx::PgConnection,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostView, HostError> {
        self.create_with(tx, access, folder_id, input, With::Many, actor, origin)
            .await
            .map(|(host, _)| host)
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_with(
        &self,
        tx: &mut sqlx::PgConnection,
        access: &crate::access::Access,
        folder_id: i64,
        input: &HostInput,
        with: With<'_>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(HostView, Vec<ServiceView>), HostError> {
        let scope = &access.scope;
        let checked = check(input)?;
        if checked.check_mode == CheckMode::SelfCheck {
            return Err(not_sentinel());
        }
        // Holds off folder deletes until this host is in place.
        folders::lock_tree(&mut *tx).await?;
        if folders::get(&mut *tx, folder_id).await?.is_none() || !scope.sees_folder(folder_id) {
            return Err(invalid("folder_id", "The folder was not found."));
        }
        let id = hosts::insert(&mut *tx, folder_id, &checked.fields())
            .await
            .map_err(name_taken)?;
        crate::devices::neighbors::recognize(&mut *tx, id).await?;
        if let With::Copy(_, source, repoint) = &with {
            sentinel_store::tags::lock(&mut *tx).await?;
            hosts::copy_config(&mut *tx, source.id, id).await?;
            let link = hosts::setting(&mut *tx, id, WEB_LINK).await?;
            if let Some(link) = link.as_ref().and_then(Value::as_str).and_then(|l| repoint.url(l)) {
                hosts::set_setting(&mut *tx, id, WEB_LINK, &json!(link)).await?;
            }
        }
        // Name and folder drive automatic tags.
        crate::tags::autofill(&mut *tx, id).await?;
        // Whether they may edit the source: only then its secrets go along.
        let mut with_secrets = true;
        if !access.can_everywhere(crate::access::Permission::InventoryEdit) {
            let members = crate::host_groups::HostGroups::membership(&mut *tx)
                .await
                .map_err(|e| match e {
                    crate::host_groups::HostGroupError::Store(e) => HostError::Store(e),
                    other => HostError::Invalid("folder_id", other.to_string()),
                })?;
            if !access.allows_host(crate::access::Permission::InventoryEdit, id, &members) {
                return Err(HostError::NotYours);
            }
            if let With::Copy(_, source, _) = &with {
                with_secrets =
                    access.allows_host(crate::access::Permission::InventoryEdit, source.id, &members);
            }
        }
        let after = if matches!(with, With::Many) {
            let host = hosts::get(&mut *tx, id, false)
                .await?
                .ok_or(HostError::NotFound)?;
            view(&host, &folder_views(&mut *tx).await?)
        } else {
            self.view(&mut *tx, id).await?
        };
        record(
            &mut *tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&after),
        )
        .await?;
        if let With::Copy(_, source, _) = &with {
            audit::audit(
                &mut *tx,
                actor,
                origin,
                &audit::AuditEvent {
                    action: "hosts.clone",
                    outcome: audit::Outcome::Success,
                    target: Some(("host", &id.to_string())),
                    detail: json!({ "from": source.id, "from_name": source.name, "name": after.name }),
                },
            )
            .await?;
        }
        let made = match with {
            With::Nothing | With::Many => Vec::new(),
            With::New(maker, inputs, credential) => {
                if let Some(credential) = credential {
                    Self::use_credential(&mut *tx, scope, id, credential, actor, origin).await?;
                }
                add_services(&mut *tx, maker, id, inputs, actor, origin).await?
            }
            With::Copy(maker, source, repoint) => {
                let made = maker
                    .copy_in(&mut *tx, source.id, id, repoint, with_secrets, actor, origin)
                    .await
                    .map_err(|e| match e {
                        ServiceError::Store(e) => e.into(),
                        e => HostError::Service(e.to_string()),
                    })?;
                // Sentinel's own host has triggers about Sentinel itself.
                if source.check_mode == CheckMode::SelfCheck {
                    return Ok((after, made));
                }
                let names: Vec<&str> = made.iter().map(|s| s.name.as_str()).collect();
                Triggers::copy_in(&mut *tx, (source.id, &source.name), id, &names, actor, origin)
                    .await
                    .map_err(|e| match e {
                        TriggerError::Store(e) => e.into(),
                        e => HostError::Service(e.to_string()),
                    })?;
                made
            }
        };
        Ok((after, made))
    }

    /// Replaces a host's fields (not its folder or state).
    ///
    /// Taking the host check away closes the problems that came from it and
    /// drops its last result, so the host does not keep an old error. Its
    /// past (state changes, closed problems, measured values) stays.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &HostInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostView, HostError> {
        let mut checked = check(input)?;
        let mut tx = self.store.pool().begin().await?;
        // Before the host, as everything that changes reminders does.
        sentinel_store::custom_fields::lock_all(&mut tx).await?;
        in_scope(scope, hosts::get(&mut tx, id, true).await?)?;
        let before = self.view(&mut tx, id).await?;
        checked.kind = input.kind.unwrap_or(before.kind);
        if checked.check_mode == CheckMode::SelfCheck
            && before.check_mode != CheckMode::SelfCheck
            && self.store.setting(crate::health::HOST_SETTING).await? != Some(json!(id))
        {
            return Err(not_sentinel());
        }
        // Asked before the change, while triggers still find its values.
        let firing = if checked.check_mode == CheckMode::None && before.check_mode != CheckMode::None {
            crate::triggers::problems_of_host_check(&mut tx, id).await?
        } else {
            Vec::new()
        };
        hosts::update(&mut tx, id, &checked.fields())
            .await
            .map_err(name_taken)?;
        crate::devices::neighbors::recognize(&mut tx, id).await?;
        if checked.check_mode == CheckMode::None && before.check_mode != CheckMode::None {
            // Nothing will ever close or replace these again.
            let why = "Host check removed";
            for (service, trigger) in firing {
                let key = ProblemKey {
                    host_id: id,
                    service: &service,
                    trigger: &trigger,
                };
                problems::close(&mut tx, &key, crate::triggers::now(), why).await?;
            }
            problems::clear_service_status(&mut tx, id, "").await?;
        }
        // Name and folder drive automatic tags.
        crate::tags::autofill(&mut tx, id).await?;
        if checked.kind != before.kind {
            // Some custom fields are only for some kinds.
            crate::custom_fields::sync_reminders(&mut tx, Some(id)).await?;
        }
        let after = self.view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Moves a host to another folder; it then inherits that folder's
    /// settings.
    pub async fn move_to(
        &self,
        scope: &Scope,
        id: i64,
        folder_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostView, HostError> {
        let mut tx = self.store.pool().begin().await?;
        folders::lock_tree(&mut tx).await?;
        in_scope(scope, hosts::get(&mut tx, id, true).await?)?;
        if folders::get(&mut tx, folder_id).await?.is_none() || !scope.sees_folder(folder_id) {
            return Err(invalid("folder_id", "The folder to move into was not found."));
        }
        let before = self.view(&mut tx, id).await?;
        hosts::set_folder(&mut tx, id, folder_id).await?;
        // Name and folder drive automatic tags.
        crate::tags::autofill(&mut tx, id).await?;
        let after = self.view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Deletes a host.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostError> {
        let mut tx = self.store.pool().begin().await?;
        self.delete_in(&mut tx, scope, id, actor, origin).await?;
        tx.commit().await?;
        Ok(())
    }

    /// [`Hosts::delete`] inside a transaction.
    pub(crate) async fn delete_in(
        &self,
        tx: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostError> {
        in_scope(scope, hosts::get(&mut *tx, id, true).await?)?;
        let before = self.view(&mut *tx, id).await?;
        // If it stands for a cluster, others have checks that it answers.
        Services::remove_virt_checks(&mut *tx, id, actor, origin)
            .await
            .map_err(|e| HostError::Service(e.to_string()))?;
        hosts::delete(&mut *tx, id).await?;
        record(
            &mut *tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(&before),
            None,
        )
        .await?;
        Ok(())
    }

    /// Enables, disables or pauses a host, with an optional note (why).
    /// Pausing starts a paused period and leaving `paused` ends it; asking
    /// for the state the host is already in only updates the note.
    ///
    /// Pausing or disabling also closes the host's open problems, with a
    /// note saying why, and drops its stored check results, in the same
    /// transaction (#30): nothing stays red for a host nobody watches, and
    /// checks start fresh (PENDING) when it is enabled again.
    pub async fn set_state(
        &self,
        scope: &Scope,
        id: i64,
        state: HostState,
        note: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostView, HostError> {
        let note = state_note(note)?;
        let note = if state == HostState::Enabled {
            String::new()
        } else {
            note
        };
        let mut tx = self.store.pool().begin().await?;
        let host = in_scope(scope, hosts::get(&mut tx, id, true).await?)?;
        let before = self.view(&mut tx, id).await?;
        if host.state == state.as_str() {
            if host.state_note == note {
                return Ok(before);
            }
            hosts::set_state_note(&mut tx, id, &note).await?;
        } else {
            hosts::set_state(&mut tx, id, state.as_str(), &note).await?;
            if state != HostState::Enabled {
                let why = match (state, note.is_empty()) {
                    (HostState::Paused, true) => "Host paused".to_owned(),
                    (HostState::Paused, false) => format!("Host paused: {note}"),
                    (_, true) => "Host disabled".to_owned(),
                    (_, false) => format!("Host disabled: {note}"),
                };
                problems::close_host(&mut tx, id, &why).await?;
                problems::clear_status(&mut tx, id).await?;
            }
        }
        let after = self.view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// A host's paused periods, newest first.
    pub async fn pauses(&self, scope: &Scope, id: i64) -> Result<Vec<PauseView>, HostError> {
        let mut conn = self.store.pool().acquire().await?;
        in_scope(scope, hosts::get(&mut conn, id, false).await?)?;
        Ok(hosts::pauses(&mut conn, id)
            .await?
            .into_iter()
            .map(|p| PauseView {
                started_at: p.started_at,
                ended_at: p.ended_at,
                note: p.note,
            })
            .collect())
    }

    /// Every inherited setting's value for this host, and where it comes
    /// from (`set_here` means overridden on the host).
    pub async fn effective_settings(
        &self,
        scope: &Scope,
        id: i64,
    ) -> Result<Vec<EffectiveSetting>, HostError> {
        let mut conn = self.store.pool().acquire().await?;
        in_scope(scope, hosts::get(&mut conn, id, false).await?)?;
        crate::rules::Evaluator::load(&mut conn)
            .await?
            .settings(id)
            .ok_or(HostError::NotFound)
    }

    /// Overrides an inherited setting on a host.
    pub async fn set_setting(
        &self,
        scope: &Scope,
        id: i64,
        key: &str,
        value: &Value,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostError> {
        let mut tx = self.store.pool().begin().await?;
        Self::set_setting_in(&mut tx, scope, id, (key, value), actor, origin).await?;
        tx.commit().await?;
        Ok(())
    }

    /// [`Hosts::set_setting`] inside a transaction.
    pub(crate) async fn set_setting_in(
        tx: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        (key, value): (&str, &Value),
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostError> {
        let value = crate::folders::check_setting(&mut *tx, key, value).await?;
        in_scope(scope, hosts::get(&mut *tx, id, true).await?)?;
        if crate::credentials::is_setting(key)
            && let Some(why) = crate::credentials::refused_on_hosts(&mut *tx, &[id], &value).await?
        {
            return Err(HostError::Invalid("value", why));
        }
        let before = hosts::setting(&mut *tx, id, key).await?;
        hosts::set_setting(&mut *tx, id, key, &value).await?;
        let action = if before.is_some() {
            ChangeAction::Update
        } else {
            ChangeAction::Create
        };
        record_setting(&mut *tx, actor, origin, (id, key), action, before, Some(value)).await?;
        Ok(())
    }

    /// Has a new host try the credential that its device accepts, unless its
    /// folder or a rule already says so.
    async fn use_credential(
        tx: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        credential: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostError> {
        let key = crate::credentials::SETTING;
        let tried = crate::rules::Evaluator::load(&mut *tx).await?.value(id, key);
        if tried.is_some_and(|v| crate::credentials::ids_in(&v).contains(&credential)) {
            return Ok(());
        }
        Self::set_setting_in(tx, scope, id, (key, &json!([credential])), actor, origin)
            .await
            .map_err(|e| match e {
                HostError::Invalid(_, why) => HostError::Invalid("credential_id", why),
                e => e,
            })
    }

    /// Removes an override, so the host inherits again. Returns false if
    /// it was not overridden.
    pub async fn unset_setting(
        &self,
        scope: &Scope,
        id: i64,
        key: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, HostError> {
        if crate::folders::resolve::InheritedDef::find(key).is_none() {
            return Err(HostError::UnknownSetting(key.to_owned()));
        }
        let mut tx = self.store.pool().begin().await?;
        in_scope(scope, hosts::get(&mut tx, id, true).await?)?;
        let Some(before) = hosts::setting(&mut tx, id, key).await? else {
            return Ok(false);
        };
        hosts::unset_setting(&mut tx, id, key).await?;
        record_setting(
            &mut tx,
            actor,
            origin,
            (id, key),
            ChangeAction::Delete,
            Some(before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }
}

async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<&HostView>,
    after: Option<&HostView>,
) -> Result<(), HostError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "host",
            object_id: &id.to_string(),
            action,
            before: before.map(|v| json!(v)),
            after: after.map(|v| json!(v)),
        },
    )
    .await?;
    Ok(())
}

async fn record_setting(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    (id, key): (i64, &str),
    action: ChangeAction,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), HostError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "host_setting",
            object_id: &format!("{id}:{key}"),
            action,
            before: before.map(|v| json!({ "host_id": id, "key": key, "value": v })),
            after: after.map(|v| json!({ "host_id": id, "key": key, "value": v })),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> HostInput {
        HostInput {
            name: name.to_owned(),
            address: Some("10.20.1.5".to_owned()),
            ..HostInput::default()
        }
    }

    #[test]
    fn names_and_addresses_are_checked() {
        assert!(check(&input(" core-sw-01 ")).is_ok_and(|c| c.name == "core-sw-01"));
        assert!(check(&input("")).is_err());
        assert!(check(&input(&"x".repeat(129))).is_err());
        let c = check(&HostInput {
            addresses: vec![
                "10.20.1.5".to_owned(),
                "2001:db8::5".to_owned(),
                "2001:db8::5".to_owned(),
                " ".to_owned(),
            ],
            ..input("ahv-01")
        });
        assert_eq!(
            c.ok().map(|c| c.addresses.iter().map(addr).collect::<Vec<_>>()),
            Some(vec!["2001:db8::5".to_owned()])
        );
        assert!(
            check(&HostInput {
                address: Some("10.20.1.300".to_owned()),
                ..input("x")
            })
            .is_err()
        );
    }

    #[test]
    fn dns_names_are_normalized() {
        assert_eq!(
            dns_name(Some(" Core-SW-01.Example.org. "))
                .ok()
                .flatten()
                .as_deref(),
            Some("core-sw-01.example.org")
        );
        assert!(dns_name(Some("")).is_ok_and(|d| d.is_none()));
        assert!(dns_name(Some("-bad.example.org")).is_err());
        assert!(dns_name(Some("a..b")).is_err());
        assert!(dns_name(Some("has space.example.org")).is_err());
    }

    #[test]
    fn check_mode_needs_something_to_reach() {
        let none = HostInput {
            address: None,
            ..input("www")
        };
        assert!(matches!(check(&none), Err(HostError::Invalid("address", _))));
        let c = check(&HostInput {
            check_mode: CheckMode::None,
            ..none.clone()
        });
        assert!(c.is_ok());
        // With only a DNS name the check uses it.
        let c = check(&HostInput {
            dns_name: Some("www.example.org".to_owned()),
            ..none.clone()
        });
        assert_eq!(c.ok().map(|c| c.check_target), Some(CheckTarget::DnsName));
        let c = check(&HostInput {
            check_mode: CheckMode::Tcp,
            ..input("db-01")
        });
        assert!(matches!(c, Err(HostError::Invalid("check_port", _))));
        let c = check(&HostInput {
            check_mode: CheckMode::Tcp,
            check_port: Some(5432),
            ..input("db-01")
        });
        assert_eq!(c.ok().and_then(|c| c.check_port), Some(5432));
        // A port without TCP is dropped.
        let c = check(&HostInput {
            check_port: Some(22),
            ..input("db-01")
        });
        assert_eq!(c.ok().and_then(|c| c.check_port), None);
    }

    #[test]
    fn links_are_web_addresses() {
        let link = |url: &str, title: &str| Link {
            title: title.to_owned(),
            url: url.to_owned(),
        };
        let ok = check_links(&[
            link("https://example.org/runbook", ""),
            link("http://10.20.1.5/", "UI"),
        ]);
        assert_eq!(
            ok.ok()
                .map(|l| l.iter().map(|l| l.title.clone()).collect::<Vec<_>>()),
            Some(vec!["example.org".to_owned(), "UI".to_owned()])
        );
        assert!(check_links(&[link("javascript:alert(1)", "x")]).is_err());
        assert!(check_links(&[link("ftp://example.org", "x")]).is_err());
        assert!(check_links(&[link("example.org", "x")]).is_err());
        assert!(check_links(&vec![link("https://example.org", ""); 21]).is_err());
    }
}
