//! Folders and sites: the tree hosts live in, and the settings that flow
//! down it.
//!
//! Rules: one root ("All hosts", id 1) that cannot be moved, deleted or
//! made a site; folder names unique among siblings (any case); no folder
//! moved into itself or below itself; no site inside another site; only
//! empty folders can be deleted. Tree changes hold one lock
//! ([`folders::lock_tree`]) so concurrent moves cannot make a cycle. Every
//! change is recorded with `record_change`. Developer notes:
//! `v2/docs/dev/folders.md`; user-facing: `v2/help/folders-and-sites.md`.

pub mod resolve;

use std::collections::HashMap;

use ipnet::IpNet;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::folders::{self, Folder, FolderFields, ROOT, SIBLING_NAME_TAKEN};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};

use crate::access::Scope;
use crate::alerts::actions::{self, Uses};
use crate::credentials;
use resolve::{INHERITED, InheritedDef, Layers, Source, ValueKind};

/// Most networks a site lists.
pub const MAX_NETWORKS: usize = 256;

/// Why a folder change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    /// No such folder.
    #[error("The folder was not found.")]
    NotFound,
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// A sibling has this name.
    #[error("Another folder in the same place already has this name.")]
    NameTaken,
    /// The root folder cannot be changed this way.
    #[error("\"All hosts\" is the top of the tree; it cannot be moved, deleted or made a site.")]
    Root,
    /// The folder still holds folders.
    #[error("Move or delete the folders and hosts inside it first.")]
    NotEmpty,
    /// A folder cannot go into itself or below itself.
    #[error("A folder cannot be moved into itself or into one of its own subfolders.")]
    Cycle,
    /// Sites are not nested.
    #[error("A site cannot be inside another site.")]
    NestedSite,
    /// Not an inherited setting.
    #[error("There is no setting named {0}.")]
    UnknownSetting(String),
    /// Someone's access (or an open invitation) is limited to this folder.
    #[error("Someone's access is limited to this folder; change their site scope first.")]
    InScope,
    /// A host group matches on this folder.
    #[error("The host group \"{0}\" uses this folder; change that group first.")]
    InHostGroup(String),
    /// A rule matches on this folder.
    #[error("A rule ({0}) uses this folder; change that rule first.")]
    InRule(String),
    /// A credential may be used in this folder.
    #[error("The credential \"{0}\" is meant for this folder; change that credential first.")]
    InCredential(String),
    /// The caller's own access is limited to this folder.
    #[error("Your access is limited to this folder, so you cannot move or delete it.")]
    ScopeRoot,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for FolderError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// Site details as given by a person.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteInput {
    /// Postal address.
    pub address: Option<String>,
    /// Latitude.
    pub latitude: Option<f64>,
    /// Longitude.
    pub longitude: Option<f64>,
    /// Networks, such as `10.20.0.0/16`.
    pub networks: Vec<String>,
}

/// A folder as given by a person (create or update).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderInput {
    /// Name.
    pub name: String,
    /// Notes (Markdown).
    pub notes: String,
    /// Site details; `Some` makes the folder a site.
    pub site: Option<SiteInput>,
}

/// Site details of a folder.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct SiteView {
    /// Postal address.
    pub address: Option<String>,
    /// Latitude.
    pub latitude: Option<f64>,
    /// Longitude.
    pub longitude: Option<f64>,
    /// Networks.
    pub networks: Vec<String>,
}

/// A folder as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct FolderView {
    /// Id (1 is "All hosts").
    pub id: i64,
    /// Parent folder (none for "All hosts").
    pub parent_id: Option<i64>,
    /// Name.
    pub name: String,
    /// Names from the top, without "All hosts" (`["HQ", "Server room"]`).
    pub path: Vec<String>,
    /// Notes (Markdown).
    pub notes: String,
    /// Notes as sanitized HTML, ready to show.
    pub notes_html: String,
    /// Site details, when the folder is a site.
    pub site: Option<SiteView>,
    /// The site this folder is in (itself, if it is one).
    pub site_id: Option<i64>,
}

/// A folder in the list of all of them.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct FolderListing {
    /// The folder.
    #[serde(flatten)]
    pub folder: FolderView,
    /// Hosts in it, with those in the folders below it.
    pub hosts: i64,
}

/// A setting's value at a folder.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct EffectiveSetting {
    /// Setting key.
    pub key: String,
    /// The value that applies.
    #[schema(value_type = Object)]
    pub value: Value,
    /// Where it came from.
    pub source: Source,
    /// Set on this folder (as opposed to inherited).
    pub set_here: bool,
}

fn site_of(f: &Folder) -> Option<SiteView> {
    f.is_site.then(|| SiteView {
        address: f.address.clone(),
        latitude: f.latitude,
        longitude: f.longitude,
        networks: f.networks.iter().map(ToString::to_string).collect(),
    })
}

/// Builds views for folders, given every folder (for paths and sites).
pub(crate) fn views(all: &[Folder]) -> Vec<FolderView> {
    let by_id: HashMap<i64, &Folder> = all.iter().map(|f| (f.id, f)).collect();
    all.iter()
        .map(|f| {
            let mut path = Vec::new();
            let mut site_id = None;
            let mut cur = Some(f);
            // Bounded by the folder count, so a damaged tree cannot loop.
            for _ in 0..=all.len() {
                let Some(c) = cur else { break };
                if c.is_site && site_id.is_none() {
                    site_id = Some(c.id);
                }
                if c.id != ROOT {
                    path.push(c.name.clone());
                }
                cur = c.parent_id.and_then(|p| by_id.get(&p).copied());
            }
            path.reverse();
            FolderView {
                id: f.id,
                parent_id: f.parent_id,
                name: f.name.clone(),
                path,
                notes: f.notes.clone(),
                notes_html: crate::markdown::render(&f.notes),
                site: site_of(f),
                site_id,
            }
        })
        .collect()
}

/// Hosts in each folder and below it, from the hosts directly in each.
fn hosts_below(all: &[Folder], direct: &[(i64, i64)]) -> HashMap<i64, i64> {
    let parents: HashMap<i64, Option<i64>> = all.iter().map(|f| (f.id, f.parent_id)).collect();
    let mut sums = HashMap::new();
    for (folder, hosts) in direct {
        let mut cur = Some(*folder);
        // Bounded, like the paths above.
        for _ in 0..=all.len() {
            let Some(id) = cur else { break };
            *sums.entry(id).or_insert(0) += hosts;
            cur = parents.get(&id).copied().flatten();
        }
    }
    sums
}

fn invalid(field: &'static str, msg: &str) -> FolderError {
    FolderError::Invalid(field, msg.to_owned())
}

/// Checked fields, ready to store.
struct Checked {
    name: String,
    notes: String,
    is_site: bool,
    address: Option<String>,
    position: Option<(f64, f64)>,
    networks: Vec<IpNet>,
}

impl Checked {
    fn fields(&self) -> FolderFields<'_> {
        FolderFields {
            name: &self.name,
            notes: &self.notes,
            is_site: self.is_site,
            address: self.address.as_deref(),
            position: self.position,
            networks: &self.networks,
        }
    }
}

fn check(input: &FolderInput) -> Result<Checked, FolderError> {
    let name = input.name.trim().to_owned();
    let n = name.chars().count();
    if n == 0 || n > 128 || name.chars().any(|c| c == '/' || c.is_control()) {
        return Err(invalid(
            "name",
            "Use 1 to 128 characters for the name, without a slash.",
        ));
    }
    if input.notes.chars().count() > 20_000 {
        return Err(invalid("notes", "Notes can be at most 20,000 characters."));
    }
    let Some(site) = &input.site else {
        return Ok(Checked {
            name,
            notes: input.notes.clone(),
            is_site: false,
            address: None,
            position: None,
            networks: Vec::new(),
        });
    };
    let address = site.address.as_deref().map(str::trim).filter(|a| !a.is_empty());
    if let Some(a) = address
        && (a.chars().count() > 512 || a.chars().any(|c| c.is_control() && c != '\n'))
    {
        return Err(invalid("address", "Use at most 512 characters for the address."));
    }
    let position = match (site.latitude, site.longitude) {
        (None, None) => None,
        (Some(lat), Some(lon)) if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => {
            Some((lat, lon))
        }
        (Some(_), Some(_)) => {
            return Err(invalid(
                "latitude",
                "Latitude is from -90 to 90 and longitude from -180 to 180.",
            ));
        }
        _ => {
            return Err(invalid(
                "latitude",
                "Give both latitude and longitude, or neither.",
            ));
        }
    };
    if site.networks.len() > MAX_NETWORKS {
        return Err(invalid("networks", "A site can list at most 256 networks."));
    }
    let mut networks = Vec::with_capacity(site.networks.len());
    for text in &site.networks {
        let text = text.trim();
        let net: IpNet = text
            .parse()
            .or_else(|_| text.parse::<std::net::IpAddr>().map(IpNet::from))
            .map_err(|_| {
                FolderError::Invalid(
                    "networks",
                    format!("{text} is not a network; write it like 10.20.0.0/16."),
                )
            })?;
        let net = net.trunc();
        if !networks.contains(&net) {
            networks.push(net);
        }
    }
    Ok(Checked {
        name,
        notes: input.notes.clone(),
        is_site: true,
        address: address.map(str::to_owned),
        position,
        networks,
    })
}

/// Folders out of scope are "not found", so their existence does not leak.
fn see(scope: &Scope, id: i64) -> Result<(), FolderError> {
    if scope.sees_folder(id) {
        Ok(())
    } else {
        Err(FolderError::NotFound)
    }
}

fn name_taken(e: StoreError) -> FolderError {
    if e.unique_violation() == Some(SIBLING_NAME_TAKEN) {
        FolderError::NameTaken
    } else {
        e.into()
    }
}

/// The folder service.
#[derive(Debug, Clone)]
pub struct Folders {
    store: Store,
}

impl Folders {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every folder in scope, with paths and host counts.
    pub async fn list(&self, scope: &Scope) -> Result<Vec<FolderListing>, FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        let all = folders::list(&mut conn).await?;
        let hosts = hosts_below(&all, &sentinel_store::hosts::count_by_folder(&mut conn).await?);
        Ok(views(&all)
            .into_iter()
            .filter(|v| scope.sees_folder(v.id))
            .map(|folder| FolderListing {
                hosts: hosts.get(&folder.id).copied().unwrap_or(0),
                folder,
            })
            .collect())
    }

    async fn view(&self, conn: &mut sqlx::PgConnection, id: i64) -> Result<FolderView, FolderError> {
        let all = folders::list(conn).await?;
        views(&all)
            .into_iter()
            .find(|v| v.id == id)
            .ok_or(FolderError::NotFound)
    }

    /// One folder in scope.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<FolderView, FolderError> {
        see(scope, id)?;
        let mut conn = self.store.pool().acquire().await?;
        self.view(&mut conn, id).await
    }

    /// Creates a folder (a site when `input.site` is set) under `parent_id`.
    pub async fn create(
        &self,
        scope: &Scope,
        parent_id: i64,
        input: &FolderInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.create_in(&mut conn, scope, parent_id, input, actor, origin)
            .await
    }

    /// [`Self::create`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn create_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        parent_id: i64,
        input: &FolderInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        let checked = check(input)?;
        let mut tx = conn.begin().await?;
        folders::lock_tree(&mut tx).await?;
        let chain = folders::chain(&mut tx, parent_id).await?;
        if chain.is_empty() || !scope.sees_folder(parent_id) {
            return Err(invalid("parent_id", "The parent folder was not found."));
        }
        if checked.is_site && chain.iter().any(|f| f.is_site) {
            return Err(FolderError::NestedSite);
        }
        let id = folders::insert(&mut tx, parent_id, &checked.fields())
            .await
            .map_err(name_taken)?;
        let view = self.view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&view),
        )
        .await?;
        tx.commit().await?;
        Ok(view)
    }

    /// Changes a folder's name, notes and site details. Making it a site
    /// is refused inside or above another site.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &FolderInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.update_in(&mut conn, scope, id, input, actor, origin).await
    }

    /// [`Self::update`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn update_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        input: &FolderInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        see(scope, id)?;
        let checked = check(input)?;
        let mut tx = conn.begin().await?;
        folders::lock_tree(&mut tx).await?;
        let chain = folders::chain(&mut tx, id).await?;
        let Some(current) = chain.first() else {
            return Err(FolderError::NotFound);
        };
        if checked.is_site && !current.is_site {
            if id == ROOT {
                return Err(FolderError::Root);
            }
            if chain[1..].iter().any(|f| f.is_site) || folders::subtree_has_site(&mut tx, id).await? {
                return Err(FolderError::NestedSite);
            }
        }
        let before = self.view(&mut tx, id).await?;
        folders::update(&mut tx, id, &checked.fields())
            .await
            .map_err(name_taken)?;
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

    /// Moves a folder, with everything in it, under `parent_id`.
    pub async fn move_to(
        &self,
        scope: &Scope,
        id: i64,
        parent_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.move_to_in(&mut conn, scope, id, parent_id, actor, origin)
            .await
    }

    /// [`Self::move_to`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn move_to_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        parent_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FolderView, FolderError> {
        see(scope, id)?;
        if id == ROOT {
            return Err(FolderError::Root);
        }
        if scope.is_root(id) {
            return Err(FolderError::ScopeRoot);
        }
        let mut tx = conn.begin().await?;
        folders::lock_tree(&mut tx).await?;
        let folder = folders::get(&mut tx, id).await?.ok_or(FolderError::NotFound)?;
        let target = folders::chain(&mut tx, parent_id).await?;
        if target.is_empty() || !scope.sees_folder(parent_id) {
            return Err(invalid("parent_id", "The folder to move into was not found."));
        }
        if target.iter().any(|f| f.id == id) {
            return Err(FolderError::Cycle);
        }
        if (folder.is_site || folders::subtree_has_site(&mut tx, id).await?)
            && target.iter().any(|f| f.is_site)
        {
            return Err(FolderError::NestedSite);
        }
        let before = self.view(&mut tx, id).await?;
        folders::set_parent(&mut tx, id, parent_id)
            .await
            .map_err(name_taken)?;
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

    /// Deletes an empty folder.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), FolderError> {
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
    ) -> Result<(), FolderError> {
        see(scope, id)?;
        if id == ROOT {
            return Err(FolderError::Root);
        }
        if scope.is_root(id) {
            return Err(FolderError::ScopeRoot);
        }
        let mut tx = conn.begin().await?;
        folders::lock_tree(&mut tx).await?;
        let before = self.view(&mut tx, id).await?;
        if folders::has_children(&mut tx, id).await?
            || sentinel_store::hosts::folder_has_hosts(&mut tx, id).await?
        {
            return Err(FolderError::NotEmpty);
        }
        if sentinel_store::roles::folder_scoped(&mut tx, id).await? {
            return Err(FolderError::InScope);
        }
        if let Some(g) = sentinel_store::host_groups::using_folder(&mut tx, id)
            .await?
            .into_iter()
            .next()
        {
            return Err(FolderError::InHostGroup(g));
        }
        if let Some(r) = crate::rules::describe(&sentinel_store::rules::using_folder(&mut tx, id).await?) {
            return Err(FolderError::InRule(r));
        }
        if let Some(a) = actions::using(&mut tx, &Uses::Folder(id)).await? {
            return Err(FolderError::InRule(a));
        }
        if let Some(c) = sentinel_store::credentials::using_folder(&mut tx, id)
            .await?
            .into_iter()
            .next()
        {
            return Err(FolderError::InCredential(c));
        }
        folders::delete(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(&before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Every inherited setting's value at this folder, and where it comes
    /// from.
    pub async fn effective_settings(
        &self,
        scope: &Scope,
        id: i64,
    ) -> Result<Vec<EffectiveSetting>, FolderError> {
        see(scope, id)?;
        let mut conn = self.store.pool().acquire().await?;
        if folders::get(&mut conn, id).await?.is_none() {
            return Err(FolderError::NotFound);
        }
        let set = folders::chain_settings(&mut conn, id).await?;
        Ok(effective(&set, &[], &HashMap::new(), Some(id)))
    }

    /// Sets an inherited setting on a folder.
    pub async fn set_setting(
        &self,
        scope: &Scope,
        id: i64,
        key: &str,
        value: &Value,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.set_setting_in(&mut conn, scope, id, key, value, actor, origin)
            .await
    }

    /// [`Self::set_setting`] on this connection, as part of its transaction if it has one.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn set_setting_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        key: &str,
        value: &Value,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), FolderError> {
        see(scope, id)?;
        let mut tx = conn.begin().await?;
        let value = check_setting(&mut tx, key, value).await?;
        if folders::get(&mut tx, id).await?.is_none() {
            return Err(FolderError::NotFound);
        }
        if credentials::is_setting(key)
            && let Some(why) = credentials::refused_in_folder(&mut tx, id, &value).await?
        {
            return Err(FolderError::Invalid("value", why));
        }
        let before = folders::setting(&mut tx, id, key).await?;
        folders::set_setting(&mut tx, id, key, &value).await?;
        let action = if before.is_some() {
            ChangeAction::Update
        } else {
            ChangeAction::Create
        };
        record_setting(&mut tx, actor, origin, id, key, action, before, Some(value)).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Removes a setting from a folder, so it inherits again. Returns false
    /// if it was not set there.
    pub async fn unset_setting(
        &self,
        scope: &Scope,
        id: i64,
        key: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, FolderError> {
        let mut conn = self.store.pool().acquire().await?;
        self.unset_setting_in(&mut conn, scope, id, key, actor, origin)
            .await
    }

    /// [`Self::unset_setting`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn unset_setting_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        key: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, FolderError> {
        if InheritedDef::find(key).is_none() {
            return Err(FolderError::UnknownSetting(key.to_owned()));
        }
        see(scope, id)?;
        let mut tx = conn.begin().await?;
        let Some(before) = folders::setting(&mut tx, id, key).await? else {
            return Ok(false);
        };
        folders::unset_setting(&mut tx, id, key).await?;
        record_setting(
            &mut tx,
            actor,
            origin,
            id,
            key,
            ChangeAction::Delete,
            Some(before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }
}

/// Every inherited setting's value given the settings on a folder chain
/// (nearest first), the rule layer (key to winning rule and value) and a
/// host's overrides. `set_here` is true for values set on `folder` or,
/// when `folder` is `None`, on the host.
pub(crate) fn effective(
    set: &[folders::FolderSetting],
    host: &[(String, Value)],
    rules: &HashMap<String, (i64, Value)>,
    folder: Option<i64>,
) -> Vec<EffectiveSetting> {
    INHERITED
        .iter()
        .map(|def| {
            let chain: Vec<_> = set
                .iter()
                .filter(|s| s.key == def.key)
                .map(|s| (s.folder_id, s.folder_name.clone(), s.value.clone()))
                .collect();
            let (value, source) = resolve::resolve(Layers {
                host: host.iter().find(|(k, _)| k == def.key).map(|(_, v)| v.clone()),
                rules: rules.get(def.key).cloned().into_iter().collect(),
                folders: chain,
                global: (def.default)(),
                ..Layers::default()
            });
            let set_here = match (&source, folder) {
                (Source::Folder { folder_id, .. }, Some(f)) => *folder_id == f,
                (Source::Host, None) => true,
                _ => false,
            };
            EffectiveSetting {
                key: def.key.to_owned(),
                value,
                source,
                set_here,
            }
        })
        .collect()
}

/// Checks a value for an inherited setting (the time zone against the
/// database). Returns the value to store.
pub(crate) async fn check_setting(
    conn: &mut sqlx::PgConnection,
    key: &str,
    value: &Value,
) -> Result<Value, FolderError> {
    let def = InheritedDef::find(key).ok_or_else(|| FolderError::UnknownSetting(key.to_owned()))?;
    let value = def.check(value).map_err(|m| FolderError::Invalid("value", m))?;
    if def.kind == ValueKind::TimeZone
        && !folders::is_time_zone(conn, value.as_str().unwrap_or_default()).await?
    {
        return Err(invalid(
            "value",
            "Unknown time zone; use a name such as America/Chicago or Europe/London.",
        ));
    }
    if def.kind == ValueKind::Credentials
        && let Some(why) = credentials::check_value(conn, key, &value).await?
    {
        return Err(FolderError::Invalid("value", why));
    }
    if def.kind == ValueKind::Runbook {
        let slug = value.as_str().unwrap_or_default();
        if !slug.is_empty() && sentinel_store::help::title(conn, slug).await?.is_none() {
            return Err(invalid("value", "There is no such article in the Help wiki."));
        }
    }
    Ok(value)
}

async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<&FolderView>,
    after: Option<&FolderView>,
) -> Result<(), FolderError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "folder",
            object_id: &id.to_string(),
            action,
            before: before.map(|v| json!(v)),
            after: after.map(|v| json!(v)),
        },
    )
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn record_setting(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    key: &str,
    action: ChangeAction,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), FolderError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "folder_setting",
            object_id: &format!("{id}:{key}"),
            action,
            before: before.map(|v| json!({ "folder_id": id, "key": key, "value": v })),
            after: after.map(|v| json!({ "folder_id": id, "key": key, "value": v })),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: i64, parent: Option<i64>, name: &str, site: bool) -> Folder {
        Folder {
            id,
            parent_id: parent,
            name: name.to_owned(),
            notes: String::new(),
            is_site: site,
            address: None,
            latitude: None,
            longitude: None,
            networks: Vec::new(),
        }
    }

    #[test]
    fn views_have_paths_and_sites() {
        let all = [
            folder(1, None, "All hosts", false),
            folder(2, Some(1), "HQ", true),
            folder(3, Some(2), "Server room", false),
            folder(4, Some(1), "External", false),
        ];
        let v = views(&all);
        assert_eq!(v[0].path, Vec::<String>::new());
        assert_eq!(v[2].path, vec!["HQ", "Server room"]);
        assert_eq!(v[2].site_id, Some(2));
        assert_eq!(v[1].site_id, Some(2));
        assert!(v[1].site.is_some());
        assert_eq!(v[3].site_id, None);
    }

    #[test]
    fn input_is_checked() {
        let ok = |name: &str| {
            check(&FolderInput {
                name: name.to_owned(),
                ..FolderInput::default()
            })
            .is_ok()
        };
        assert!(ok(" Server room "));
        assert!(!ok(""));
        assert!(!ok("a/b"));
        assert!(!ok(&"x".repeat(129)));

        let site = |s: SiteInput| {
            check(&FolderInput {
                name: "HQ".to_owned(),
                notes: String::new(),
                site: Some(s),
            })
        };
        let c = site(SiteInput {
            networks: vec![
                "10.20.1.7/24".to_owned(),
                "10.20.1.0/24".to_owned(),
                "10.30.0.1".to_owned(),
            ],
            latitude: Some(29.7),
            longitude: Some(-95.4),
            ..SiteInput::default()
        });
        let c = c.ok();
        assert_eq!(
            c.map(|c| c.networks.iter().map(ToString::to_string).collect::<Vec<_>>()),
            Some(vec!["10.20.1.0/24".to_owned(), "10.30.0.1/32".to_owned()])
        );
        assert!(
            site(SiteInput {
                latitude: Some(91.0),
                longitude: Some(0.0),
                ..SiteInput::default()
            })
            .is_err()
        );
        assert!(
            site(SiteInput {
                latitude: Some(1.0),
                ..SiteInput::default()
            })
            .is_err()
        );
        assert!(
            site(SiteInput {
                networks: vec!["core".to_owned()],
                ..SiteInput::default()
            })
            .is_err()
        );
    }
}
