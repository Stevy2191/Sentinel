//! Tags (task C3): tag groups, a host's tag in each group, and auto-fill.
//!
//! A host's tag in a group comes from, first to last: the host (set by a
//! person), the nearest folder above it, Sentinel's auto-fill, the group's
//! default. Site is never stored: it is the host's site folder. Auto-fill
//! derives Category, Criticality and Patch group from Role, and puts
//! guesses it is unsure of (Role or Environment from the host name) in
//! "Needs a look". Developer notes: `v2/docs/dev/tags.md`; user-facing:
//! `v2/help/tags-and-labels.md`.

use std::collections::{HashMap, HashSet};

use sentinel_store::agents;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::folders::{self, Folder};
use sentinel_store::hosts;
use sentinel_store::services;
use sentinel_store::status::HostKinds;
use sentinel_store::tags::{self, CHOICE_NAME_TAKEN, GROUP_NAME_TAKEN, Tag, TagChoice, TagGroup};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::alerts::actions::{self, Uses};

/// Why a tag change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum TagError {
    /// No such group, choice, host or folder (or out of scope).
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Another group or choice has this name.
    #[error("{0}")]
    Taken(&'static str),
    /// Built-in groups and choices stay.
    #[error("Built-in groups and choices cannot be deleted; rename or hide them instead.")]
    BuiltIn,
    /// A choice to delete is still used.
    #[error("The choice \"{0}\" is still set on hosts or folders; change those first.")]
    InUse(String),
    /// A host group matches on it.
    #[error("The host group \"{0}\" uses it; change that group first.")]
    InHostGroup(String),
    /// A rule matches on it.
    #[error("A rule ({0}) uses it; change that rule first.")]
    InRule(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for TagError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn invalid(field: &'static str, msg: &str) -> TagError {
    TagError::Invalid(field, msg.to_owned())
}

/// For those that only read and know no other error.
pub(crate) fn as_store(e: TagError) -> StoreError {
    match e {
        TagError::Store(e) => e,
        other => StoreError::Query(sqlx::Error::Protocol(other.to_string())),
    }
}

fn taken(e: StoreError) -> TagError {
    match e.unique_violation() {
        Some(GROUP_NAME_TAKEN) => TagError::Taken("Another tag group already has this name."),
        Some(CHOICE_NAME_TAKEN) => TagError::Taken("Two choices in a group cannot have the same name."),
        _ => e.into(),
    }
}

/// Where a host's tag comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TagSource {
    /// Set on the host by a person.
    Host,
    /// Set on a folder above it.
    Folder {
        /// The folder.
        folder_id: i64,
        /// Its name.
        folder_name: String,
    },
    /// Filled in by Sentinel.
    Automatic,
    /// The group's default.
    Default,
    /// The host's site (Site group).
    Site,
}

/// A choice as the API shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChoiceView {
    /// Id (for the Site group: the site folder's id).
    pub id: i64,
    /// Name.
    pub name: String,
    /// Built-in key, e.g. `core`.
    pub built_in: Option<String>,
    /// The group's default.
    pub is_default: bool,
}

/// A group as the API shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GroupView {
    /// Id.
    pub id: i64,
    /// Built-in key (`role`, `criticality`, `environment`, `site`,
    /// `category`, `owner_team`, `patch_group`); none for your own.
    pub built_in: Option<String>,
    /// Name.
    pub name: String,
    /// What it drives.
    pub description: String,
    /// How it is filled in.
    pub filled_by: String,
    /// Hidden from pickers.
    pub hidden: bool,
    /// Choices are managed elsewhere (Site: Folders and sites).
    pub read_only: bool,
    /// Choices.
    pub choices: Vec<ChoiceView>,
    /// Hosts (that you can see) with a tag in this group.
    pub hosts: usize,
    /// Hosts without one.
    pub unset: usize,
    /// Open "Needs a look" guesses for this group.
    pub to_check: usize,
}

/// A host's tag in one group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostTagView {
    /// Group id.
    pub group_id: i64,
    /// Group name.
    pub group: String,
    /// Choice id (Site: the site folder's id); none when unset.
    pub choice_id: Option<i64>,
    /// Choice name.
    pub choice: Option<String>,
    /// Where it comes from; none when unset.
    pub source: Option<TagSource>,
}

/// A folder's own tag in one group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FolderTagView {
    /// Group id.
    pub group_id: i64,
    /// Group name.
    pub group: String,
    /// Choice id.
    pub choice_id: i64,
    /// Choice name.
    pub choice: String,
}

/// A guess in "Needs a look".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SuggestionView {
    /// Host id.
    pub host_id: i64,
    /// Host name.
    pub host: String,
    /// Group id.
    pub group_id: i64,
    /// Group name.
    pub group: String,
    /// Guessed choice id.
    pub choice_id: i64,
    /// Guessed choice name.
    pub choice: String,
    /// Why Sentinel was unsure.
    pub reason: String,
}

/// What Sentinel fills in from a Role: (group, choice) keys.
fn derived_from_role(role: &str) -> [(&'static str, Option<&'static str>); 3] {
    let category = match role {
        "core" | "distribution" | "access" | "router" | "firewall" => Some("network"),
        "wireless_ap" => Some("wireless"),
        "server" | "storage" => Some("servers"),
        "hypervisor" => Some("hypervisors"),
        "ups" => Some("power"),
        "camera" => Some("cameras"),
        "phone" => Some("phones"),
        _ => None,
    };
    let criticality = matches!(role, "core" | "firewall" | "hypervisor").then_some("high");
    let patch = matches!(role, "server" | "hypervisor").then_some("group_a");
    [
        ("category", category),
        ("criticality", criticality),
        ("patch_group", patch),
    ]
}

/// Lower-case words of a host name (`core-sw-01` → `core`, `sw`).
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
}

/// A Role guessed from a host name, if any word gives one.
fn role_from_name(name: &str) -> Option<&'static str> {
    words(name).find_map(|w| {
        Some(match w.as_str() {
            "core" => "core",
            "dist" | "distribution" => "distribution",
            "sw" | "switch" | "access" | "acc" | "edge" => "access",
            "rtr" | "router" | "gw" => "router",
            "fw" | "firewall" | "asa" => "firewall",
            "ap" | "wap" => "wireless_ap",
            "srv" | "server" | "vm" | "app" | "db" | "dc" | "web" => "server",
            "esx" | "esxi" | "ahv" | "hv" | "hyperv" => "hypervisor",
            "nas" | "san" | "storage" => "storage",
            "ups" => "ups",
            "prn" | "printer" | "mfp" => "printer",
            "cam" | "camera" | "nvr" => "camera",
            "phone" | "voip" => "phone",
            _ => return None,
        })
    })
}

/// An Environment guessed from a host name, if any word gives one.
fn environment_from_name(name: &str) -> Option<(&'static str, &'static str)> {
    words(name).find_map(|w| match w.as_str() {
        "test" | "tst" => Some(("test", "\"test\" in the name only")),
        "lab" => Some(("lab", "\"lab\" in the name only")),
        "dr" => Some(("dr", "\"dr\" in the name only")),
        _ => None,
    })
}

/// Load no host tags (for views that need only groups and folders).
const NO_HOST: Option<i64> = Some(-1);

/// Every host's tag in every group: `(host id, tag group id)` to choice id
/// (for Site, the site folder id). Host groups (C4) and rules (C5) match on
/// this.
pub async fn resolved(conn: &mut PgConnection) -> Result<HashMap<(i64, i64), i64>, TagError> {
    let snap = Snapshot::load(conn, None).await?;
    let mut out = HashMap::new();
    for h in hosts::list(conn).await? {
        for g in &snap.groups {
            if let Some((choice, _)) = snap.resolve(h.id, h.folder_id, g) {
                out.insert((h.id, g.id), choice);
            }
        }
    }
    Ok(out)
}

/// Every host's choice in a built-in tag group. Hosts without one are left
/// out.
pub async fn by_built_in(conn: &mut PgConnection, group: &str) -> Result<HashMap<i64, TagChoice>, TagError> {
    let snap = Snapshot::load(conn, None).await?;
    let Some(g) = snap.groups.iter().find(|g| g.built_in.as_deref() == Some(group)) else {
        return Ok(HashMap::new());
    };
    Ok(hosts::list(conn)
        .await?
        .into_iter()
        .filter_map(|h| {
            let (choice, _) = snap.resolve(h.id, h.folder_id, g)?;
            Some((h.id, snap.choice(choice)?.clone()))
        })
        .collect())
}

/// What each host is, in a word or two: its Role tag, or what it was added as.
/// A server with an agent is a server, whatever it was added as; so is a media
/// server.
pub async fn kinds(conn: &mut PgConnection) -> Result<HostKinds, TagError> {
    let roles = by_built_in(conn, "role").await?;
    let agents: HashSet<i64> = agents::trusted(conn).await?.into_iter().map(|(_, h)| h).collect();
    let media: HashSet<i64> = services::media_hosts(conn).await?.into_iter().collect();
    let virt = sentinel_store::virt::kinds(conn).await?;
    let mut out = HostKinds::default();
    for h in hosts::list(conn).await? {
        out.names.push(match roles.get(&h.id) {
            Some(role) => role_as_kind(role),
            None if h.check_mode == "self" || agents.contains(&h.id) => "Server".to_owned(),
            None if media.contains(&h.id) => "Media server".to_owned(),
            None => match virt.get(&h.id).filter(|_| h.kind == "device") {
                Some(word) => (*word).to_owned(),
                None => crate::hosts::kind_name(&h.kind).to_owned(),
            },
        });
        out.hosts.push(h.id);
    }
    Ok(out)
}

/// "core" alone says little beside a host; a name people chose stays theirs.
fn role_as_kind(role: &TagChoice) -> String {
    match (role.built_in.as_deref(), role.name.as_str()) {
        (Some("core"), "core") => "Core switch".to_owned(),
        (Some("distribution"), "distribution") => "Distribution switch".to_owned(),
        (Some("access"), "access") => "Access switch".to_owned(),
        (_, name) => {
            let mut chars = name.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

/// A host's built-in Role, if it has one, and its type.
pub async fn role_of(
    conn: &mut PgConnection,
    host: i64,
) -> Result<Option<(Option<String>, String)>, TagError> {
    let Some(h) = hosts::get(conn, host, false).await? else {
        return Ok(None);
    };
    let snap = Snapshot::load(conn, Some(host)).await?;
    Ok(Some((snap.resolved_key(h.id, h.folder_id, "role"), h.kind)))
}

/// The hosts that have one of these choices in every tag group the choices
/// are from: "server or hypervisor, and critical". An unknown choice matches
/// nothing.
pub async fn hosts_with(conn: &mut PgConnection, choices: &[i64]) -> Result<Vec<i64>, TagError> {
    let snap = Snapshot::load(conn, None).await?;
    let mut wanted: HashMap<i64, Vec<i64>> = HashMap::new();
    for id in choices {
        let Some(c) = snap.choice(*id) else {
            return Ok(Vec::new());
        };
        wanted.entry(c.group_id).or_default().push(*id);
    }
    let groups: Vec<_> = snap
        .groups
        .iter()
        .filter_map(|g| Some((g, wanted.get(&g.id)?)))
        .collect();
    Ok(hosts::list(conn)
        .await?
        .into_iter()
        .filter(|h| {
            groups.iter().all(|(g, ids)| {
                snap.resolve(h.id, h.folder_id, g)
                    .is_some_and(|(choice, _)| ids.contains(&choice))
            })
        })
        .map(|h| h.id)
        .collect())
}

/// Resolved tags of several hosts, `(host id, folder id)`, in every group
/// (bulk edit's preview). Groups without a value are left out.
pub(crate) async fn resolved_views(
    conn: &mut PgConnection,
    hosts: &[(i64, i64)],
) -> Result<HashMap<i64, Vec<HostTagView>>, TagError> {
    let snap = Snapshot::load(conn, None).await?;
    Ok(snap.views(hosts, |_, _| true))
}

/// The tags of these hosts, `(host id, folder id)`, for the Hosts list: those
/// people set on the host first, then those from its folders, then what
/// Sentinel filled in. Site has its own column there; hidden groups are left out.
pub(crate) async fn listed(
    conn: &mut PgConnection,
    hosts: &[(i64, i64)],
) -> Result<HashMap<i64, Vec<HostTagView>>, TagError> {
    let snap = Snapshot::load(conn, None).await?;
    let mut all = snap.views(hosts, |g, source| !g.hidden && !matches!(source, TagSource::Site));
    for tags in all.values_mut() {
        tags.sort_by_key(|t| match t.source {
            Some(TagSource::Host) => 0,
            Some(TagSource::Folder { .. }) => 1,
            Some(TagSource::Automatic) => 2,
            _ => 3,
        });
    }
    Ok(all)
}

/// Everything tag resolution needs, read once.
struct Snapshot {
    groups: Vec<TagGroup>,
    choices: Vec<TagChoice>,
    folders: HashMap<i64, Folder>,
    folder_tags: HashMap<(i64, i64), i64>,
    host_tags: HashMap<(i64, i64), (i64, bool)>,
}

impl Snapshot {
    async fn load(conn: &mut PgConnection, host: Option<i64>) -> Result<Self, TagError> {
        Ok(Self {
            groups: tags::groups(conn).await?,
            choices: tags::choices(conn).await?,
            folders: folders::list(conn)
                .await?
                .into_iter()
                .map(|f| (f.id, f))
                .collect(),
            folder_tags: tags::folder_tags(conn)
                .await?
                .into_iter()
                .map(|t: Tag| ((t.target, t.group_id), t.choice_id))
                .collect(),
            host_tags: tags::host_tags(conn, host)
                .await?
                .into_iter()
                .map(|t| ((t.target, t.group_id), (t.choice_id, t.manual)))
                .collect(),
        })
    }

    fn group(&self, key: &str) -> Option<&TagGroup> {
        self.groups.iter().find(|g| g.built_in.as_deref() == Some(key))
    }

    fn choice(&self, id: i64) -> Option<&TagChoice> {
        self.choices.iter().find(|c| c.id == id)
    }

    fn choice_by_key(&self, group: i64, key: &str) -> Option<&TagChoice> {
        self.choices
            .iter()
            .find(|c| c.group_id == group && c.built_in.as_deref() == Some(key))
    }

    /// Folder ids from `folder` up to the root.
    fn chain(&self, folder: i64) -> Vec<i64> {
        let mut out = Vec::new();
        let mut at = Some(folder);
        while let Some(id) = at {
            if out.contains(&id) {
                break;
            }
            out.push(id);
            at = self.folders.get(&id).and_then(|f| f.parent_id);
        }
        out
    }

    fn site(&self, folder: i64) -> Option<&Folder> {
        self.chain(folder)
            .into_iter()
            .filter_map(|id| self.folders.get(&id))
            .find(|f| f.is_site)
    }

    /// A host's tag in a group: (choice id, source).
    fn resolve(&self, host: i64, folder: i64, group: &TagGroup) -> Option<(i64, TagSource)> {
        if group.built_in.as_deref() == Some("site") {
            return self.site(folder).map(|f| (f.id, TagSource::Site));
        }
        let own = self.host_tags.get(&(host, group.id));
        if let Some((choice, true)) = own {
            return Some((*choice, TagSource::Host));
        }
        for f in self.chain(folder) {
            if let Some(choice) = self.folder_tags.get(&(f, group.id)) {
                let folder_name = self.folders.get(&f).map(|x| x.name.clone()).unwrap_or_default();
                return Some((
                    *choice,
                    TagSource::Folder {
                        folder_id: f,
                        folder_name,
                    },
                ));
            }
        }
        if let Some((choice, false)) = own {
            return Some((*choice, TagSource::Automatic));
        }
        self.choices
            .iter()
            .find(|c| c.group_id == group.id && c.is_default)
            .map(|c| (c.id, TagSource::Default))
    }

    /// The tags of hosts, `(host id, folder id)`, that `keep` wants.
    fn views(
        &self,
        hosts: &[(i64, i64)],
        keep: impl Fn(&TagGroup, &TagSource) -> bool,
    ) -> HashMap<i64, Vec<HostTagView>> {
        hosts
            .iter()
            .map(|&(host, folder)| {
                let views = self
                    .groups
                    .iter()
                    .filter_map(|g| {
                        let (choice, source) = self.resolve(host, folder, g)?;
                        keep(g, &source).then(|| HostTagView {
                            group_id: g.id,
                            group: g.name.clone(),
                            choice_id: Some(choice),
                            choice: self.choice_name(g, choice),
                            source: Some(source),
                        })
                    })
                    .collect();
                (host, views)
            })
            .collect()
    }

    fn resolved_key(&self, host: i64, folder: i64, key: &str) -> Option<String> {
        let group = self.group(key)?;
        let (choice, _) = self.resolve(host, folder, group)?;
        self.choice(choice).and_then(|c| c.built_in.clone())
    }

    fn choice_name(&self, group: &TagGroup, id: i64) -> Option<String> {
        if group.built_in.as_deref() == Some("site") {
            self.folders.get(&id).map(|f| f.name.clone())
        } else {
            self.choice(id).map(|c| c.name.clone())
        }
    }
}

/// Fills in a host's automatic tags and guesses. Run after anything that
/// can change them (host added, renamed or moved, a tag set). Holds the
/// tags lock until the transaction ends.
pub async fn autofill(conn: &mut PgConnection, host_id: i64) -> Result<(), TagError> {
    tags::lock(conn).await?;
    let Some(host) = hosts::get(conn, host_id, false).await? else {
        return Ok(());
    };
    let snap = Snapshot::load(conn, Some(host_id)).await?;
    let (Some(role), Some(env)) = (snap.group("role"), snap.group("environment")) else {
        return Ok(());
    };

    // Role: guessed from the name only when nothing else says.
    match snap.resolve(host.id, host.folder_id, role) {
        Some(_) => tags::drop_suggestion(conn, host.id, role.id).await?,
        None => match role_from_name(&host.name).and_then(|k| snap.choice_by_key(role.id, k)) {
            Some(c) => tags::suggest(conn, host.id, role.id, c.id, "guessed from the name only").await?,
            None => tags::drop_suggestion(conn, host.id, role.id).await?,
        },
    }
    // Environment: a name hint that disagrees with the folder.
    let guess = environment_from_name(&host.name)
        .and_then(|(k, why)| snap.choice_by_key(env.id, k).map(|c| (c, why)));
    let current = snap.resolve(host.id, host.folder_id, env);
    match (guess, current) {
        (Some((c, _)), Some((now, _))) if c.id == now => tags::drop_suggestion(conn, host.id, env.id).await?,
        (Some((_, _)), Some((_, TagSource::Host))) | (None, _) => {
            tags::drop_suggestion(conn, host.id, env.id).await?;
        }
        (Some((c, why)), _) => tags::suggest(conn, host.id, env.id, c.id, why).await?,
    }
    // Derived from Role.
    let role_key = snap.resolved_key(host.id, host.folder_id, "role");
    let derived = role_key.as_deref().map(derived_from_role);
    for key in ["category", "criticality", "patch_group"] {
        let Some(group) = snap.group(key) else { continue };
        let want = derived
            .iter()
            .flatten()
            .find(|(g, _)| *g == key)
            .and_then(|(_, c)| *c)
            .and_then(|c| snap.choice_by_key(group.id, c));
        match want {
            Some(c) => tags::set_host_tag(conn, host.id, group.id, c.id, false).await?,
            None => {
                tags::unset_host_tag(conn, host.id, group.id, true).await?;
            }
        }
    }
    Ok(())
}

/// Auto-fill for every host in a folder and below.
async fn autofill_folder(conn: &mut PgConnection, folder: i64) -> Result<(), TagError> {
    let all = folders::list(conn).await?;
    let mut below = vec![folder];
    let mut i = 0;
    while i < below.len() {
        let at = below[i];
        below.extend(all.iter().filter(|f| f.parent_id == Some(at)).map(|f| f.id));
        i += 1;
    }
    for h in hosts::list(conn)
        .await?
        .into_iter()
        .filter(|h| below.contains(&h.folder_id))
    {
        autofill(conn, h.id).await?;
    }
    Ok(())
}

/// A group as given by a person.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupInput {
    /// Name.
    pub name: String,
    /// What it drives.
    pub description: String,
    /// Hidden from pickers.
    pub hidden: bool,
    /// Choices in order: `(existing id, name)`; choices left out are
    /// deleted (if unused and not built in).
    pub choices: Vec<(Option<i64>, String)>,
}

fn check_name(field: &'static str, name: &str) -> Result<String, TagError> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0 || n > 64 || name.chars().any(char::is_control) {
        return Err(invalid(field, "Use 1 to 64 characters."));
    }
    if name.starts_with('~') {
        return Err(invalid(field, "Names cannot start with \"~\"."));
    }
    Ok(name.to_owned())
}

fn check_group(input: &GroupInput) -> Result<GroupInput, TagError> {
    let description = input.description.trim().to_owned();
    if description.chars().count() > 500 {
        return Err(invalid("description", "Use at most 500 characters."));
    }
    if input.choices.len() > 100 {
        return Err(invalid("choices", "A group can have at most 100 choices."));
    }
    let mut choices = Vec::new();
    for (id, name) in &input.choices {
        let name = check_name("choices", name)?;
        if choices
            .iter()
            .any(|(_, n): &(Option<i64>, String)| n.eq_ignore_ascii_case(&name))
        {
            return Err(TagError::Taken(
                "Two choices in a group cannot have the same name.",
            ));
        }
        choices.push((*id, name));
    }
    Ok(GroupInput {
        name: check_name("name", &input.name)?,
        description,
        hidden: input.hidden,
        choices,
    })
}

async fn audit_tag(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    action: &str,
    target: (&str, String),
    detail: Value,
) -> Result<(), TagError> {
    audit::audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some((target.0, &target.1)),
            detail,
        },
    )
    .await?;
    Ok(())
}

/// The tags service.
#[derive(Debug, Clone)]
pub struct Tags {
    store: Store,
}

impl Tags {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every group with its choices and how many hosts (in scope) have it.
    pub async fn groups(&self, scope: &Scope) -> Result<Vec<GroupView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let snap = Snapshot::load(&mut conn, None).await?;
        let visible: Vec<_> = hosts::list(&mut conn)
            .await?
            .into_iter()
            .filter(|h| scope.sees_folder(h.folder_id))
            .collect();
        let open = tags::suggestions(&mut conn).await?;
        Ok(snap
            .groups
            .iter()
            .map(|g| {
                let site = g.built_in.as_deref() == Some("site");
                let choices = if site {
                    let mut sites: Vec<_> = snap.folders.values().filter(|f| f.is_site).collect();
                    sites.sort_by_key(|a| a.name.to_lowercase());
                    sites
                        .into_iter()
                        .filter(|f| scope.sees_folder(f.id))
                        .map(|f| ChoiceView {
                            id: f.id,
                            name: f.name.clone(),
                            built_in: None,
                            is_default: false,
                        })
                        .collect()
                } else {
                    snap.choices
                        .iter()
                        .filter(|c| c.group_id == g.id)
                        .map(|c| ChoiceView {
                            id: c.id,
                            name: c.name.clone(),
                            built_in: c.built_in.clone(),
                            is_default: c.is_default,
                        })
                        .collect()
                };
                let hosts = visible
                    .iter()
                    .filter(|h| snap.resolve(h.id, h.folder_id, g).is_some())
                    .count();
                GroupView {
                    id: g.id,
                    built_in: g.built_in.clone(),
                    name: g.name.clone(),
                    description: g.description.clone(),
                    filled_by: g.filled_by.clone(),
                    hidden: g.hidden,
                    read_only: site,
                    choices,
                    hosts,
                    unset: visible.len() - hosts,
                    to_check: open
                        .iter()
                        .filter(|s| s.group_id == g.id && visible.iter().any(|h| h.id == s.host_id))
                        .count(),
                }
            })
            .collect())
    }

    async fn group_view(&self, id: i64) -> Result<GroupView, TagError> {
        self.groups(&Scope::All)
            .await?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or(TagError::NotFound("The tag group"))
    }

    /// Makes a group of your own.
    pub async fn create_group(
        &self,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<GroupView, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.create_group_in(&mut conn, input, actor, origin).await?;
        drop(conn);
        self.group_view(done).await
    }

    /// [`Self::create_group`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn create_group_in(
        &self,
        conn: &mut PgConnection,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, TagError> {
        let input = check_group(input)?;
        let mut tx = conn.begin().await?;
        tags::lock(&mut tx).await?;
        let id = tags::insert_group(&mut tx, &input.name, &input.description)
            .await
            .map_err(taken)?;
        tags::update_group(&mut tx, id, &input.name, &input.description, input.hidden).await?;
        for (i, (_, name)) in input.choices.iter().enumerate() {
            tags::insert_choice(&mut tx, id, name, pos(i))
                .await
                .map_err(taken)?;
        }
        let detail =
            json!({ "name": input.name, "choices": input.choices.iter().map(|c| &c.1).collect::<Vec<_>>() });
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.group.create",
            ("tag_group", id.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Renames, describes or hides a group and replaces its choices.
    /// Built-in choices and choices in use cannot be removed; the Site
    /// group's choices are its sites, so it takes none.
    pub async fn update_group(
        &self,
        id: i64,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<GroupView, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.update_group_in(&mut conn, id, input, actor, origin).await?;
        drop(conn);
        self.group_view(done).await
    }

    /// [`Self::update_group`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn update_group_in(
        &self,
        conn: &mut PgConnection,
        id: i64,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, TagError> {
        let input = check_group(input)?;
        let mut tx = conn.begin().await?;
        tags::lock(&mut tx).await?;
        let snap = Snapshot::load(&mut tx, NO_HOST).await?;
        let group = snap
            .groups
            .iter()
            .find(|g| g.id == id)
            .ok_or(TagError::NotFound("The tag group"))?;
        let site = group.built_in.as_deref() == Some("site");
        if site && !input.choices.is_empty() {
            return Err(invalid(
                "choices",
                "Site choices are your sites; change them in Folders and sites.",
            ));
        }
        tags::update_group(&mut tx, id, &input.name, &input.description, input.hidden)
            .await
            .map_err(taken)?;
        if !site {
            let current: Vec<_> = snap.choices.iter().filter(|c| c.group_id == id).collect();
            for c in &current {
                if input.choices.iter().any(|(cid, _)| *cid == Some(c.id)) {
                    continue;
                }
                if c.built_in.is_some() {
                    return Err(TagError::BuiltIn);
                }
                if let Some(g) = sentinel_store::host_groups::using_tag(&mut tx, id, Some(c.id))
                    .await?
                    .into_iter()
                    .next()
                {
                    return Err(TagError::InHostGroup(g));
                }
                if let Some(r) =
                    crate::rules::describe(&sentinel_store::rules::using_tag(&mut tx, id, Some(c.id)).await?)
                {
                    return Err(TagError::InRule(r));
                }
                if let Some(a) = actions::using(&mut tx, &Uses::Tag(id, Some(c.id))).await? {
                    return Err(TagError::InRule(a));
                }
                if tags::choice_in_use(&mut tx, c.id).await? {
                    return Err(TagError::InUse(c.name.clone()));
                }
                tags::delete_choice(&mut tx, c.id).await?;
            }
            // Park kept names first so swaps and renames cannot collide.
            for (cid, _) in &input.choices {
                if let Some(cid) = cid {
                    if !current.iter().any(|c| c.id == *cid) {
                        return Err(invalid("choices", "A choice id is not in this group."));
                    }
                    tags::update_choice(&mut tx, *cid, &format!("~{cid}"), 0).await?;
                }
            }
            for (i, (cid, name)) in input.choices.iter().enumerate() {
                match cid {
                    Some(cid) => tags::update_choice(&mut tx, *cid, name, pos(i))
                        .await
                        .map_err(taken)?,
                    None => {
                        tags::insert_choice(&mut tx, id, name, pos(i))
                            .await
                            .map_err(taken)?;
                    }
                }
            }
        }
        let detail = json!({ "name": input.name, "hidden": input.hidden,
                             "choices": input.choices.iter().map(|c| &c.1).collect::<Vec<_>>() });
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.group.update",
            ("tag_group", id.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Deletes a group of your own, with its tags.
    pub async fn delete_group(&self, id: i64, actor: &Actor, origin: &Origin) -> Result<(), TagError> {
        let mut conn = self.store.pool().acquire().await?;
        self.delete_group_in(&mut conn, id, actor, origin).await
    }

    /// [`Self::delete_group`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn delete_group_in(
        &self,
        conn: &mut PgConnection,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TagError> {
        let mut tx = conn.begin().await?;
        tags::lock(&mut tx).await?;
        let groups = tags::groups(&mut tx).await?;
        let group = groups
            .iter()
            .find(|g| g.id == id)
            .ok_or(TagError::NotFound("The tag group"))?;
        if let Some(g) = sentinel_store::host_groups::using_tag(&mut tx, id, None)
            .await?
            .into_iter()
            .next()
        {
            return Err(TagError::InHostGroup(g));
        }
        if let Some(r) = crate::rules::describe(&sentinel_store::rules::using_tag(&mut tx, id, None).await?) {
            return Err(TagError::InRule(r));
        }
        if let Some(a) = actions::using(&mut tx, &Uses::Tag(id, None)).await? {
            return Err(TagError::InRule(a));
        }
        if !tags::delete_group(&mut tx, id).await? {
            return Err(TagError::BuiltIn);
        }
        let detail = json!({ "name": group.name });
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.group.delete",
            ("tag_group", id.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// "Reset built-ins to defaults": built-in names, descriptions, order
    /// and choices as shipped, and shown again. Your own groups and the
    /// choices you added stay (added choices move after the built-in ones).
    pub async fn reset_built_ins(&self, actor: &Actor, origin: &Origin) -> Result<(), TagError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::reset_built_ins_in(&mut conn, actor, origin).await
    }

    /// [`Self::reset_built_ins`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn reset_built_ins_in(
        conn: &mut PgConnection,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TagError> {
        let mut tx = conn.begin().await?;
        tags::lock(&mut tx).await?;
        tags::reset_built_ins(&mut tx).await.map_err(|e| match taken(e) {
            TagError::Taken(_) => TagError::Taken(
                "One of your own groups or added choices has a built-in name; rename it first.",
            ),
            other => other,
        })?;
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.reset",
            ("tag_group", "built-ins".to_owned()),
            json!({}),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A host's tag in every group.
    pub async fn host_tags(&self, scope: &Scope, host_id: i64) -> Result<Vec<HostTagView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let host = hosts::get(&mut conn, host_id, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(TagError::NotFound("The host"))?;
        let snap = Snapshot::load(&mut conn, Some(host_id)).await?;
        Ok(snap
            .groups
            .iter()
            .map(|g| {
                let found = snap.resolve(host.id, host.folder_id, g);
                HostTagView {
                    group_id: g.id,
                    group: g.name.clone(),
                    choice_id: found.as_ref().map(|f| f.0),
                    choice: found.as_ref().and_then(|f| snap.choice_name(g, f.0)),
                    source: found.map(|f| f.1),
                }
            })
            .collect())
    }

    /// Checks that `choice` belongs to `group` and the group takes tags.
    pub(crate) async fn checked(
        conn: &mut PgConnection,
        group: i64,
        choice: i64,
    ) -> Result<(TagGroup, TagChoice), TagError> {
        let g = tags::groups(conn)
            .await?
            .into_iter()
            .find(|g| g.id == group)
            .ok_or(TagError::NotFound("The tag group"))?;
        if g.built_in.as_deref() == Some("site") {
            return Err(invalid(
                "group_id",
                "Site comes from the folder; move the host to change it.",
            ));
        }
        let c = tags::choices(conn)
            .await?
            .into_iter()
            .find(|c| c.id == choice && c.group_id == group)
            .ok_or_else(|| invalid("choice_id", "That choice is not in this group."))?;
        Ok((g, c))
    }

    /// Sets (with `Some`) or clears a host's own tag in a group.
    pub async fn set_host_tag(
        &self,
        scope: &Scope,
        host_id: i64,
        group: i64,
        choice: Option<i64>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<HostTagView>, TagError> {
        let mut tx = self.store.pool().begin().await?;
        tags::lock(&mut tx).await?;
        hosts::get(&mut tx, host_id, true)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(TagError::NotFound("The host"))?;
        let detail = match choice {
            Some(choice) => {
                let (g, c) = Self::checked(&mut tx, group, choice).await?;
                tags::set_host_tag(&mut tx, host_id, group, choice, true).await?;
                tags::drop_suggestion(&mut tx, host_id, group).await?;
                json!({ "group": g.name, "choice": c.name })
            }
            None => {
                tags::unset_host_tag(&mut tx, host_id, group, false).await?;
                json!({ "group_id": group, "choice": null })
            }
        };
        autofill(&mut tx, host_id).await?;
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.host.set",
            ("host", host_id.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        self.host_tags(scope, host_id).await
    }

    /// A folder's own tags.
    pub async fn folder_tags(&self, scope: &Scope, folder: i64) -> Result<Vec<FolderTagView>, TagError> {
        if !scope.sees_folder(folder) {
            return Err(TagError::NotFound("The folder"));
        }
        let mut conn = self.store.pool().acquire().await?;
        if folders::get(&mut conn, folder).await?.is_none() {
            return Err(TagError::NotFound("The folder"));
        }
        let snap = Snapshot::load(&mut conn, NO_HOST).await?;
        Ok(snap
            .groups
            .iter()
            .filter_map(|g| {
                let choice = snap.choice(*snap.folder_tags.get(&(folder, g.id))?)?;
                Some(FolderTagView {
                    group_id: g.id,
                    group: g.name.clone(),
                    choice_id: choice.id,
                    choice: choice.name.clone(),
                })
            })
            .collect())
    }

    /// Sets (with `Some`) or clears a folder's tag in a group; hosts below
    /// it follow unless they or a closer folder say otherwise.
    pub async fn set_folder_tag(
        &self,
        scope: &Scope,
        folder: i64,
        group: i64,
        choice: Option<i64>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<FolderTagView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self
            .set_folder_tag_in(&mut conn, scope, folder, group, choice, actor, origin)
            .await?;
        drop(conn);
        self.folder_tags(scope, done).await
    }

    /// [`Self::set_folder_tag`] on this connection, as part of its transaction if it has one.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn set_folder_tag_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        folder: i64,
        group: i64,
        choice: Option<i64>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, TagError> {
        if !scope.sees_folder(folder) {
            return Err(TagError::NotFound("The folder"));
        }
        let mut tx = conn.begin().await?;
        tags::lock(&mut tx).await?;
        if folders::get(&mut tx, folder).await?.is_none() {
            return Err(TagError::NotFound("The folder"));
        }
        let detail = match choice {
            Some(choice) => {
                let (g, c) = Self::checked(&mut tx, group, choice).await?;
                tags::set_folder_tag(&mut tx, folder, group, choice).await?;
                json!({ "group": g.name, "choice": c.name })
            }
            None => {
                tags::unset_folder_tag(&mut tx, folder, group).await?;
                json!({ "group_id": group, "choice": null })
            }
        };
        autofill_folder(&mut tx, folder).await?;
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.folder.set",
            ("folder", folder.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        Ok(folder)
    }

    /// Open guesses for hosts in scope.
    pub async fn needs_a_look(&self, scope: &Scope) -> Result<Vec<SuggestionView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let snap = Snapshot::load(&mut conn, NO_HOST).await?;
        let hosts: HashMap<i64, _> = hosts::list(&mut conn)
            .await?
            .into_iter()
            .filter(|h| scope.sees_folder(h.folder_id))
            .map(|h| (h.id, h.name))
            .collect();
        Ok(tags::suggestions(&mut conn)
            .await?
            .into_iter()
            .filter_map(|s| {
                let host = hosts.get(&s.host_id)?.clone();
                let group = snap.groups.iter().find(|g| g.id == s.group_id)?;
                Some(SuggestionView {
                    host_id: s.host_id,
                    host,
                    group_id: s.group_id,
                    group: group.name.clone(),
                    choice_id: s.choice_id,
                    choice: snap.choice(s.choice_id)?.name.clone(),
                    reason: s.reason,
                })
            })
            .collect())
    }

    /// Accepts guesses: each becomes the host's own tag. Returns how many.
    pub async fn accept(
        &self,
        scope: &Scope,
        items: &[(i64, i64)],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<usize, TagError> {
        let open = self.needs_a_look(scope).await?;
        let mut tx = self.store.pool().begin().await?;
        let mut done = 0;
        for (host, group) in items {
            let s = open
                .iter()
                .find(|s| s.host_id == *host && s.group_id == *group)
                .ok_or(TagError::NotFound("The guess"))?;
            tags::lock(&mut tx).await?;
            tags::set_host_tag(&mut tx, s.host_id, s.group_id, s.choice_id, true).await?;
            tags::drop_suggestion(&mut tx, s.host_id, s.group_id).await?;
            autofill(&mut tx, s.host_id).await?;
            let detail = json!({ "group": s.group, "choice": s.choice, "accepted": true });
            audit_tag(
                &mut tx,
                actor,
                origin,
                "tags.host.set",
                ("host", s.host_id.to_string()),
                detail,
            )
            .await?;
            done += 1;
        }
        tx.commit().await?;
        Ok(done)
    }

    /// Dismisses a guess; it is not made again.
    pub async fn dismiss(
        &self,
        scope: &Scope,
        host: i64,
        group: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TagError> {
        let mut tx = self.store.pool().begin().await?;
        hosts::get(&mut tx, host, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(TagError::NotFound("The guess"))?;
        if !tags::dismiss(&mut tx, host, group).await? {
            return Err(TagError::NotFound("The guess"));
        }
        let detail = json!({ "group_id": group, "dismissed": true });
        audit_tag(
            &mut tx,
            actor,
            origin,
            "tags.host.dismiss",
            ("host", host.to_string()),
            detail,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn pos(i: usize) -> i32 {
    i32::try_from(i + 1).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_guesses() {
        assert_eq!(role_from_name("core-sw-01"), Some("core"));
        assert_eq!(role_from_name("sw-annex-02"), Some("access"));
        assert_eq!(role_from_name("ups-wh-01"), Some("ups"));
        assert_eq!(role_from_name("ahv-01"), Some("hypervisor"));
        assert_eq!(role_from_name("vm-test-app01"), Some("server"));
        assert_eq!(role_from_name("reception"), None);
        assert_eq!(environment_from_name("vm-test-app01").map(|e| e.0), Some("test"));
        assert_eq!(environment_from_name("latest-build"), None);
    }

    #[test]
    fn role_drives_category_criticality_and_patching() {
        assert_eq!(
            derived_from_role("hypervisor"),
            [
                ("category", Some("hypervisors")),
                ("criticality", Some("high")),
                ("patch_group", Some("group_a"))
            ]
        );
        assert_eq!(derived_from_role("server")[0].1, Some("servers"));
        assert_eq!(derived_from_role("printer")[0].1, None);
    }

    #[test]
    fn group_input_is_checked() {
        let ok = check_group(&GroupInput {
            name: " Department ".to_owned(),
            choices: vec![(None, "Finance".to_owned()), (None, "Courts".to_owned())],
            ..GroupInput::default()
        });
        assert!(ok.is_ok_and(|g| g.name == "Department"));
        let dup = check_group(&GroupInput {
            name: "x".to_owned(),
            choices: vec![(None, "A".to_owned()), (None, "a".to_owned())],
            ..GroupInput::default()
        });
        assert!(dup.is_err());
        assert!(check_name("name", "~1").is_err());
    }
}
