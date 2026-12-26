//! Host groups (task C4): named sets of hosts for rules, downtimes, actions
//! and reports. A host is a member when it matches the group's conditions
//! or was picked by hand. Conditions on the same thing (folders; one tag
//! group; one label key) are alternatives; different things must all
//! match. A group with no conditions holds only the hosts picked for it.
//! Membership is worked out when asked, so it follows moves and tag changes
//! at once. Developer notes: `v2/docs/dev/host-groups.md`; user-facing:
//! `v2/help/host-groups.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::host_groups::{self, Condition, NAME_TAKEN};
use sentinel_store::{Store, StoreError, folders, hosts, labels, tags as tag_store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::alerts::actions::{self, Uses};
use crate::tags::{self, TagError};

/// Most conditions in one group.
pub const MAX_CONDITIONS: usize = 50;
/// Most hosts picked by hand for one group.
pub const MAX_PICKED: usize = 2000;

/// Why a host group change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum HostGroupError {
    /// No such group or host (or out of scope).
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Another group has this name.
    #[error("Another host group already has this name.")]
    NameTaken,
    /// Host groups span sites, so people limited to some sites cannot
    /// change them.
    #[error("Your access is limited to some sites, so you cannot change host groups.")]
    Scoped,
    /// A role's grant uses the group.
    #[error("The role \"{0}\" gives permissions on this host group; change that role first.")]
    InRole(String),
    /// A rule matches on the group.
    #[error("A rule ({0}) uses this host group; change that rule first.")]
    InRule(String),
    /// A credential may be used on the group.
    #[error("The credential \"{0}\" is meant for this host group; change that credential first.")]
    InCredential(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for HostGroupError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl From<TagError> for HostGroupError {
    fn from(e: TagError) -> Self {
        match e {
            TagError::Store(e) => Self::Store(e),
            other => Self::Invalid("conditions", other.to_string()),
        }
    }
}

fn invalid(field: &'static str, msg: &str) -> HostGroupError {
    HostGroupError::Invalid(field, msg.to_owned())
}

/// A condition as given by a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConditionInput {
    /// Hosts in this folder (and, unless `subfolders` is false, below it).
    Folder {
        /// Folder.
        folder_id: i64,
        /// Include subfolders (default true).
        #[serde(default = "yes")]
        subfolders: bool,
    },
    /// Hosts whose tag in the group is this choice (for Site, the site's
    /// folder id).
    Tag {
        /// Tag group.
        group_id: i64,
        /// Choice.
        choice_id: i64,
    },
    /// Hosts with this label; any value when `value` is left out.
    Label {
        /// Key.
        key: String,
        /// Value.
        #[serde(default)]
        value: Option<String>,
    },
}

fn yes() -> bool {
    true
}

impl From<&Condition> for ConditionInput {
    fn from(c: &Condition) -> Self {
        match c {
            Condition::Folder {
                folder_id,
                subfolders,
            } => Self::Folder {
                folder_id: *folder_id,
                subfolders: *subfolders,
            },
            Condition::Tag { group_id, choice_id } => Self::Tag {
                group_id: *group_id,
                choice_id: *choice_id,
            },
            Condition::Label { key, value } => Self::Label {
                key: key.clone(),
                value: value.clone(),
            },
        }
    }
}

/// A group as given by a person.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostGroupInput {
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Conditions.
    pub conditions: Vec<ConditionInput>,
    /// Hosts picked by hand.
    pub hosts: Vec<i64>,
}

/// A condition as the API shows it, with names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConditionView {
    /// Hosts in a folder.
    Folder {
        /// Folder.
        folder_id: i64,
        /// Its path, when the folder is in your scope.
        folder: Option<String>,
        /// Include subfolders.
        subfolders: bool,
    },
    /// Hosts with a tag.
    Tag {
        /// Tag group.
        group_id: i64,
        /// Its name.
        group: String,
        /// Choice (for Site, the site's folder id).
        choice_id: i64,
        /// Its name, when known and in your scope.
        choice: Option<String>,
    },
    /// Hosts with a label.
    Label {
        /// Key.
        key: String,
        /// Value; any when none.
        value: Option<String>,
    },
}

/// A host group as the API shows it. Hosts and counts are those in your
/// scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostGroupView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Conditions, in the order given.
    pub conditions: Vec<ConditionView>,
    /// Hosts picked by hand (in your scope).
    pub hosts: Vec<i64>,
    /// How many hosts are members (in your scope).
    pub members: usize,
}

/// A member host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MemberView {
    /// Host id.
    pub id: i64,
    /// Host name.
    pub name: String,
    /// Matches the conditions.
    pub matched: bool,
    /// Picked by hand.
    pub picked: bool,
}

/// A group a host is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GroupRef {
    /// Group id.
    pub id: i64,
    /// Group name.
    pub name: String,
}

/// What one host looks like to the matcher.
#[derive(Debug, Clone, Default)]
pub struct HostFacts {
    /// Host name.
    pub name: String,
    /// Its folder and every folder above it.
    pub folders: Vec<i64>,
    /// Resolved tags: tag group id to choice id.
    pub tags: HashMap<i64, i64>,
    /// Labels: key to value.
    pub labels: HashMap<String, String>,
    /// Host groups it is in (filled by [`facts`]).
    pub groups: BTreeSet<i64>,
}

/// Which "thing" a condition is about (conditions on the same thing are
/// alternatives) and whether the host matches it.
pub(crate) fn hit(host: &HostFacts, c: &Condition) -> (String, bool) {
    match c {
        Condition::Folder {
            folder_id,
            subfolders,
        } => {
            let hit = if *subfolders {
                host.folders.contains(folder_id)
            } else {
                host.folders.first() == Some(folder_id)
            };
            ("folder".to_owned(), hit)
        }
        Condition::Tag { group_id, choice_id } => (
            format!("tag:{group_id}"),
            host.tags.get(group_id) == Some(choice_id),
        ),
        Condition::Label { key, value } => {
            let hit = host
                .labels
                .get(key)
                .is_some_and(|v| value.as_ref().is_none_or(|want| want == v));
            (format!("label:{key}"), hit)
        }
    }
}

/// Whether a host matches these conditions (false for none).
pub fn matches(host: &HostFacts, conditions: &[Condition]) -> bool {
    if conditions.is_empty() {
        return false;
    }
    // Alternatives per "thing": folders, each tag group, each label key.
    let mut things: BTreeMap<String, bool> = BTreeMap::new();
    for c in conditions {
        let (thing, hit) = hit(host, c);
        *things.entry(thing).or_insert(false) |= hit;
    }
    things.values().all(|hit| *hit)
}

/// Everything membership needs, read once.
struct World {
    groups: Vec<host_groups::HostGroup>,
    conditions: Vec<(i64, Condition)>,
    picked: Vec<(i64, i64)>,
    hosts: Vec<hosts::Host>,
    facts: HashMap<i64, HostFacts>,
}

impl World {
    async fn load(conn: &mut PgConnection) -> Result<Self, HostGroupError> {
        let folders: HashMap<i64, folders::Folder> = folders::list(conn)
            .await?
            .into_iter()
            .map(|f| (f.id, f))
            .collect();
        let hosts = hosts::list(conn).await?;
        let resolved = tags::resolved(conn).await?;
        let mut facts: HashMap<i64, HostFacts> = hosts
            .iter()
            .map(|h| {
                (
                    h.id,
                    HostFacts {
                        name: h.name.clone(),
                        folders: chain(&folders, h.folder_id),
                        ..HostFacts::default()
                    },
                )
            })
            .collect();
        for ((host, group), choice) in resolved {
            if let Some(f) = facts.get_mut(&host) {
                f.tags.insert(group, choice);
            }
        }
        for l in labels::list(conn, None).await? {
            if let Some(f) = facts.get_mut(&l.host_id) {
                f.labels.insert(l.key, l.value);
            }
        }
        Ok(Self {
            groups: host_groups::list(conn).await?,
            conditions: host_groups::conditions(conn).await?,
            picked: host_groups::picked(conn).await?,
            hosts,
            facts,
        })
    }

    fn conditions_of(&self, group: i64) -> Vec<Condition> {
        self.conditions
            .iter()
            .filter(|(g, _)| *g == group)
            .map(|(_, c)| c.clone())
            .collect()
    }

    /// Members of a group: host id to (matched, picked).
    fn members(&self, group: i64) -> BTreeMap<i64, (bool, bool)> {
        let conditions = self.conditions_of(group);
        let mut out = BTreeMap::new();
        if !conditions.is_empty() {
            for h in &self.hosts {
                if self.facts.get(&h.id).is_some_and(|f| matches(f, &conditions)) {
                    out.insert(h.id, (true, false));
                }
            }
        }
        for (_, host) in self.picked.iter().filter(|(g, _)| *g == group) {
            out.entry(*host).or_insert((false, false)).1 = true;
        }
        out
    }

    fn sees_host(&self, scope: &Scope, host: i64) -> bool {
        self.hosts
            .iter()
            .any(|h| h.id == host && scope.sees_folder(h.folder_id))
    }
}

/// Folder ids from `folder` up to the root.
fn chain(folders: &HashMap<i64, folders::Folder>, folder: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let mut at = Some(folder);
    while let Some(id) = at {
        if out.contains(&id) {
            break;
        }
        out.push(id);
        at = folders.get(&id).and_then(|f| f.parent_id);
    }
    out
}

/// Folders and tags, read once, for checking and showing conditions
/// (shared with rules).
pub(crate) struct Catalog {
    folders: HashMap<i64, folders::Folder>,
    groups: Vec<tag_store::TagGroup>,
    choices: Vec<tag_store::TagChoice>,
}

impl Catalog {
    pub(crate) async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        Ok(Self {
            folders: folders::list(conn)
                .await?
                .into_iter()
                .map(|f| (f.id, f))
                .collect(),
            groups: tag_store::groups(conn).await?,
            choices: tag_store::choices(conn).await?,
        })
    }

    /// Checks a condition against what exists; returns the stored form.
    pub(crate) fn check(&self, c: &ConditionInput) -> Result<Condition, HostGroupError> {
        Ok(match c {
            ConditionInput::Folder {
                folder_id,
                subfolders,
            } => {
                if !self.folders.contains_key(folder_id) {
                    return Err(invalid("conditions", "A folder in the conditions was not found."));
                }
                Condition::Folder {
                    folder_id: *folder_id,
                    subfolders: *subfolders,
                }
            }
            ConditionInput::Tag { group_id, choice_id } => {
                let g =
                    self.groups.iter().find(|g| g.id == *group_id).ok_or_else(|| {
                        invalid("conditions", "A tag group in the conditions was not found.")
                    })?;
                let ok = if g.built_in.as_deref() == Some("site") {
                    self.folders.get(choice_id).is_some_and(|f| f.is_site)
                } else {
                    self.choices
                        .iter()
                        .any(|x| x.id == *choice_id && x.group_id == g.id)
                };
                if !ok {
                    return Err(invalid(
                        "conditions",
                        &format!(
                            "A choice in the conditions is not in the tag group \"{}\".",
                            g.name
                        ),
                    ));
                }
                Condition::Tag {
                    group_id: *group_id,
                    choice_id: *choice_id,
                }
            }
            ConditionInput::Label { key, value } => {
                let (key, value) = match value {
                    Some(v) => {
                        let (k, v) = crate::labels::check_label(key, v)?;
                        (k, Some(v))
                    }
                    None => (crate::labels::check_label(key, "any")?.0, None),
                };
                Condition::Label { key, value }
            }
        })
    }

    /// A condition with names, as `scope` may see it.
    pub(crate) fn view(&self, scope: &Scope, c: &Condition) -> ConditionView {
        match c {
            Condition::Folder {
                folder_id,
                subfolders,
            } => ConditionView::Folder {
                folder_id: *folder_id,
                folder: scope.sees_folder(*folder_id).then(|| self.path(*folder_id)),
                subfolders: *subfolders,
            },
            Condition::Tag { group_id, choice_id } => {
                let tg = self.groups.iter().find(|t| t.id == *group_id);
                let site = tg.is_some_and(|t| t.built_in.as_deref() == Some("site"));
                let choice = if site {
                    self.folders
                        .get(choice_id)
                        .filter(|f| scope.sees_folder(f.id))
                        .map(|f| f.name.clone())
                } else {
                    self.choices
                        .iter()
                        .find(|x| x.id == *choice_id)
                        .map(|x| x.name.clone())
                };
                ConditionView::Tag {
                    group_id: *group_id,
                    group: tg.map(|t| t.name.clone()).unwrap_or_default(),
                    choice_id: *choice_id,
                    choice,
                }
            }
            Condition::Label { key, value } => ConditionView::Label {
                key: key.clone(),
                value: value.clone(),
            },
        }
    }

    /// `Role: core`, for the audit log.
    pub(crate) fn tag_name(&self, group_id: i64, choice_id: i64) -> String {
        match self.view(&Scope::All, &Condition::Tag { group_id, choice_id }) {
            ConditionView::Tag { group, choice, .. } => {
                format!("{group}: {}", choice.unwrap_or_else(|| "deleted".to_owned()))
            }
            _ => String::new(),
        }
    }

    fn path(&self, folder: i64) -> String {
        let mut names: Vec<_> = chain(&self.folders, folder)
            .into_iter()
            .filter_map(|id| self.folders.get(&id).map(|f| f.name.clone()))
            .collect();
        names.reverse();
        names.join(" / ")
    }
}

fn check_name(name: &str) -> Result<String, HostGroupError> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0 || n > 64 || name.chars().any(char::is_control) {
        return Err(invalid("name", "Use 1 to 64 characters."));
    }
    Ok(name.to_owned())
}

/// Checks a group against what exists; returns the stored form.
async fn check(
    conn: &mut PgConnection,
    input: &HostGroupInput,
) -> Result<(String, String, Vec<Condition>, Vec<i64>), HostGroupError> {
    let name = check_name(&input.name)?;
    let description = input.description.trim().to_owned();
    if description.chars().count() > 500 {
        return Err(invalid("description", "Use at most 500 characters."));
    }
    if input.conditions.len() > MAX_CONDITIONS {
        return Err(invalid(
            "conditions",
            "A host group can have at most 50 conditions.",
        ));
    }
    if input.hosts.len() > MAX_PICKED {
        return Err(invalid(
            "hosts",
            "Pick at most 2,000 hosts; use conditions for more.",
        ));
    }
    let catalog = Catalog::load(conn).await?;
    let mut out = Vec::new();
    for c in &input.conditions {
        let c = catalog.check(c)?;
        if !out.contains(&c) {
            out.push(c);
        }
    }
    let known: BTreeSet<i64> = hosts::list(conn).await?.into_iter().map(|h| h.id).collect();
    let picked: BTreeSet<i64> = input.hosts.iter().copied().collect();
    if !picked.is_subset(&known) {
        return Err(invalid("hosts", "A picked host was not found."));
    }
    Ok((name, description, out, picked.into_iter().collect()))
}

fn taken(e: StoreError) -> HostGroupError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        HostGroupError::NameTaken
    } else {
        e.into()
    }
}

/// The host groups service.
#[derive(Debug, Clone)]
pub struct HostGroups {
    store: Store,
}

impl HostGroups {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    fn view(world: &World, scope: &Scope, group: &host_groups::HostGroup) -> HostGroupView {
        HostGroupView {
            id: group.id,
            name: group.name.clone(),
            description: group.description.clone(),
            conditions: Vec::new(),
            hosts: world
                .picked
                .iter()
                .filter(|(g, h)| *g == group.id && world.sees_host(scope, *h))
                .map(|(_, h)| *h)
                .collect(),
            members: world
                .members(group.id)
                .keys()
                .filter(|h| world.sees_host(scope, **h))
                .count(),
        }
    }

    async fn views(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
    ) -> Result<Vec<HostGroupView>, HostGroupError> {
        let world = World::load(conn).await?;
        let catalog = Catalog::load(conn).await?;
        Ok(world
            .groups
            .iter()
            .map(|g| {
                let mut v = Self::view(&world, scope, g);
                v.conditions = world
                    .conditions_of(g.id)
                    .iter()
                    .map(|c| catalog.view(scope, c))
                    .collect();
                v
            })
            .collect())
    }

    /// Every group, by name.
    pub async fn list(&self, scope: &Scope) -> Result<Vec<HostGroupView>, HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        self.views(&mut conn, scope).await
    }

    /// One group.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<HostGroupView, HostGroupError> {
        self.list(scope)
            .await?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or(HostGroupError::NotFound("The host group"))
    }

    /// A group's members in your scope, by name.
    pub async fn members(&self, scope: &Scope, id: i64) -> Result<Vec<MemberView>, HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        let world = World::load(&mut conn).await?;
        if !world.groups.iter().any(|g| g.id == id) {
            return Err(HostGroupError::NotFound("The host group"));
        }
        let members = world.members(id);
        let mut out: Vec<_> = world
            .hosts
            .iter()
            .filter(|h| scope.sees_folder(h.folder_id))
            .filter_map(|h| {
                members.get(&h.id).map(|(matched, picked)| MemberView {
                    id: h.id,
                    name: h.name.clone(),
                    matched: *matched,
                    picked: *picked,
                })
            })
            .collect();
        out.sort_by_key(|m| m.name.to_lowercase());
        Ok(out)
    }

    /// The groups a host is in.
    pub async fn of_host(&self, scope: &Scope, host: i64) -> Result<Vec<GroupRef>, HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        let world = World::load(&mut conn).await?;
        if !world.sees_host(scope, host) {
            return Err(HostGroupError::NotFound("The host"));
        }
        Ok(world
            .groups
            .iter()
            .filter(|g| world.members(g.id).contains_key(&host))
            .map(|g| GroupRef {
                id: g.id,
                name: g.name.clone(),
            })
            .collect())
    }

    /// What every host looks like to matchers, with the host groups it is
    /// in. Not scoped; callers filter.
    pub async fn facts(conn: &mut PgConnection) -> Result<HashMap<i64, HostFacts>, HostGroupError> {
        let world = World::load(conn).await?;
        let mut facts = world.facts.clone();
        for g in &world.groups {
            for host in world.members(g.id).into_keys() {
                if let Some(f) = facts.get_mut(&host) {
                    f.groups.insert(g.id);
                }
            }
        }
        Ok(facts)
    }

    /// Every group's members, for rules and other features: group id to
    /// host ids. Not scoped; callers filter.
    pub async fn membership(conn: &mut PgConnection) -> Result<HashMap<i64, BTreeSet<i64>>, HostGroupError> {
        let world = World::load(conn).await?;
        Ok(world
            .groups
            .iter()
            .map(|g| (g.id, world.members(g.id).into_keys().collect()))
            .collect())
    }

    /// Makes a group.
    pub async fn create(
        &self,
        scope: &Scope,
        input: &HostGroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostGroupView, HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.create_in(&mut conn, scope, input, actor, origin).await?;
        drop(conn);
        self.get(scope, done).await
    }

    /// [`Self::create`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn create_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        input: &HostGroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, HostGroupError> {
        unscoped(scope)?;
        let mut tx = conn.begin().await?;
        host_groups::lock(&mut tx).await?;
        let (name, description, conditions, picked) = check(&mut tx, input).await?;
        let id = host_groups::insert(&mut tx, &name, &description)
            .await
            .map_err(taken)?;
        host_groups::replace_members(&mut tx, id, &conditions, &picked).await?;
        let after = stored(&name, &description, &conditions, &picked);
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Changes a group: name, description, conditions and picked hosts.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &HostGroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<HostGroupView, HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.update_in(&mut conn, scope, id, input, actor, origin).await?;
        drop(conn);
        self.get(scope, done).await
    }

    /// [`Self::update`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn update_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        input: &HostGroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, HostGroupError> {
        unscoped(scope)?;
        let mut tx = conn.begin().await?;
        host_groups::lock(&mut tx).await?;
        let before = load_stored(&mut tx, id).await?;
        let (name, description, conditions, picked) = check(&mut tx, input).await?;
        host_groups::update(&mut tx, id, &name, &description)
            .await
            .map_err(taken)?;
        host_groups::replace_members(&mut tx, id, &conditions, &picked).await?;
        let after = stored(&name, &description, &conditions, &picked);
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(before),
            Some(after),
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Deletes a group.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostGroupError> {
        let mut conn = self.store.pool().acquire().await?;
        self.delete_in(&mut conn, scope, id, actor, origin).await
    }

    /// [`Self::delete`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn delete_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), HostGroupError> {
        unscoped(scope)?;
        let mut tx = conn.begin().await?;
        host_groups::lock(&mut tx).await?;
        let before = load_stored(&mut tx, id).await?;
        if let Some(role) = sentinel_store::roles::using_host_group(&mut tx, id)
            .await?
            .into_iter()
            .next()
        {
            return Err(HostGroupError::InRole(role));
        }
        if let Some(r) = crate::rules::describe(&sentinel_store::rules::using_host_group(&mut tx, id).await?)
        {
            return Err(HostGroupError::InRule(r));
        }
        if let Some(a) = actions::using(&mut tx, &Uses::HostGroup(id)).await? {
            return Err(HostGroupError::InRule(a));
        }
        if let Some(c) = sentinel_store::credentials::using_host_group(&mut tx, id)
            .await?
            .into_iter()
            .next()
        {
            return Err(HostGroupError::InCredential(c));
        }
        if let Some(r) = sentinel_store::config_rules::of_group(&mut tx, id)
            .await?
            .into_iter()
            .next()
        {
            return Err(HostGroupError::InRule(format!("{r}, on the Config backup page")));
        }
        host_groups::delete(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn unscoped(scope: &Scope) -> Result<(), HostGroupError> {
    match scope {
        Scope::All => Ok(()),
        Scope::Folders { .. } => Err(HostGroupError::Scoped),
    }
}

fn stored(name: &str, description: &str, conditions: &[Condition], hosts: &[i64]) -> serde_json::Value {
    json!({
        "name": name,
        "description": description,
        "conditions": conditions.iter().map(ConditionInput::from).collect::<Vec<_>>(),
        "hosts": hosts,
    })
}

async fn load_stored(conn: &mut PgConnection, id: i64) -> Result<serde_json::Value, HostGroupError> {
    let g = host_groups::list(conn)
        .await?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or(HostGroupError::NotFound("The host group"))?;
    let conditions: Vec<_> = host_groups::conditions(conn)
        .await?
        .into_iter()
        .filter(|(gid, _)| *gid == id)
        .map(|(_, c)| c)
        .collect();
    let picked: Vec<_> = host_groups::picked(conn)
        .await?
        .into_iter()
        .filter(|(gid, _)| *gid == id)
        .map(|(_, h)| h)
        .collect();
    Ok(stored(&g.name, &g.description, &conditions, &picked))
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), HostGroupError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "host_group",
            object_id: &id.to_string(),
            action,
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(folders: &[i64], tags: &[(i64, i64)], labels: &[(&str, &str)]) -> HostFacts {
        HostFacts {
            folders: folders.to_vec(),
            tags: tags.iter().copied().collect(),
            labels: labels
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..HostFacts::default()
        }
    }

    #[test]
    fn same_thing_is_or_different_things_are_and() {
        // A host in folder 10 (below 5, below the root 1), Role core,
        // Criticality high, label app:dns.
        let h = host(&[10, 5, 1], &[(1, 100), (2, 200)], &[("app", "dns")]);
        let folder = |id, subfolders| Condition::Folder {
            folder_id: id,
            subfolders,
        };
        let tag = |g, c| Condition::Tag {
            group_id: g,
            choice_id: c,
        };
        let label = |k: &str, v: Option<&str>| Condition::Label {
            key: k.to_owned(),
            value: v.map(str::to_owned),
        };
        assert!(!matches(&h, &[]));
        assert!(matches(&h, &[folder(5, true)]));
        assert!(!matches(&h, &[folder(5, false)]));
        assert!(matches(&h, &[folder(10, false)]));
        // Two folders: either will do.
        assert!(matches(&h, &[folder(7, true), folder(5, true)]));
        // Role core or distribution, and Criticality high.
        assert!(matches(&h, &[tag(1, 101), tag(1, 100), tag(2, 200)]));
        assert!(!matches(&h, &[tag(1, 100), tag(2, 201)]));
        // Labels: key only, key and value.
        assert!(matches(&h, &[label("app", None)]));
        assert!(matches(
            &h,
            &[label("app", Some("dhcp")), label("app", Some("dns"))]
        ));
        assert!(!matches(&h, &[label("app", Some("dhcp"))]));
        assert!(!matches(&h, &[label("rack", None)]));
        // Everything together.
        assert!(matches(&h, &[folder(5, true), tag(1, 100), label("app", None)]));
        assert!(!matches(&h, &[folder(5, true), tag(1, 100), label("rack", None)]));
    }
}
