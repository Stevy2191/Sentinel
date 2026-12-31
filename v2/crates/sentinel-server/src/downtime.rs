//! Scheduled downtime (phase 2, C1): checks go on, problems open and close,
//! and nobody is told. A downtime names hosts, services, folders, tags or
//! host groups; [`refresh`] keeps the hosts that comes down to up to date.
//! Developer notes: `v2/docs/dev/downtime.md`; user-facing:
//! `v2/help/downtime.md`.

mod series;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::downtimes::{self as store, Cover, Downtime, Filter, Target};
use sentinel_store::host_groups::Condition;
use sentinel_store::{Store, StoreError, downtime_series, folders, hosts, lines, services, telling};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::access::{Access, Permission, Reach, Scope};
use crate::host_groups::{Catalog, ConditionInput, ConditionView, HostFacts, HostGroups, matches};
use crate::ingest::rfc3339;
use crate::problems::parse_time;

pub use series::{Calendar, CalendarEntry, DowntimeSummary, NextTime, Repeats, SeriesRequest, SeriesView};

/// Most things one downtime can be for.
pub const MAX_TARGETS: usize = 100;
/// The longest downtime, and the furthest ahead one can begin.
const YEAR: i64 = 366 * 86_400;
/// How often hosts are matched again and held problems let go.
const TICK: Duration = Duration::from_secs(15);

/// Something a downtime is for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TargetInput {
    /// A host with all its services.
    Host {
        /// Host.
        host_id: i64,
    },
    /// One service.
    Service {
        /// Service.
        service_id: i64,
    },
    /// Every host in this folder or site and below it.
    Folder {
        /// Folder.
        folder_id: i64,
    },
    /// Every host with this tag.
    Tag {
        /// Tag group.
        group_id: i64,
        /// Choice (for Site, the site's folder id).
        choice_id: i64,
    },
    /// Every host of a host group.
    HostGroup {
        /// Host group.
        host_group_id: i64,
    },
}

/// A new downtime.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct DowntimeRequest {
    /// Begins (RFC 3339); now when left out or already past.
    #[serde(default)]
    pub starts_at: Option<String>,
    /// Ends (RFC 3339), within a year of its start.
    pub ends_at: String,
    /// Why, 1 to 500 characters.
    pub reason: String,
    /// What it is for, 1 to 100 things.
    pub targets: Vec<TargetInput>,
}

/// Changes to a downtime; what is left out stays.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct DowntimePatch {
    /// Begins; only while it has not begun.
    #[serde(default)]
    pub starts_at: Option<String>,
    /// Ends.
    #[serde(default)]
    pub ends_at: Option<String>,
    /// Why.
    #[serde(default)]
    pub reason: Option<String>,
    /// What it is for.
    #[serde(default)]
    pub targets: Option<Vec<TargetInput>>,
}

/// Something a downtime is for, with its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TargetView {
    /// `host`, `service`, `folder`, `tag` or `host_group`.
    pub kind: String,
    /// Its id (a tag's choice); null when it is outside your sites.
    pub id: Option<i64>,
    /// The tag's group.
    pub group_id: Option<i64>,
    /// Its name when this was planned: `core-sw-01`, `nas-01 / Backup`,
    /// `Role: core`.
    pub name: String,
}

/// A downtime.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DowntimeView {
    /// Id.
    pub id: i64,
    /// `upcoming`, `active`, `ended` or `canceled` (ended before it began).
    pub state: String,
    /// Begins (RFC 3339).
    pub starts_at: String,
    /// Planned end.
    pub ends_at: String,
    /// Why.
    pub reason: String,
    /// Who planned it.
    pub by: String,
    /// When.
    pub created_at: String,
    /// Ended early.
    pub ended_at: Option<String>,
    /// By.
    pub ended_by: Option<String>,
    /// The recurring downtime it was made from.
    pub series_id: Option<i64>,
    /// The day of that one, `YYYY-MM-DD`.
    pub series_day: Option<String>,
    /// What it is for.
    pub targets: Vec<TargetView>,
    /// Whole hosts it is or was for.
    pub hosts: i64,
    /// Single services it is or was for.
    pub services: i64,
    /// You may change and end it.
    pub can_change: bool,
}

/// Why a downtime was refused.
#[derive(Debug, thiserror::Error)]
pub enum DowntimeError {
    /// No such downtime (for this person).
    #[error("The downtime was not found.")]
    NotFound,
    /// It is over.
    #[error("This downtime is over.")]
    Over,
    /// Not on these hosts.
    #[error("You do not have permission to do this.")]
    Forbidden,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for DowntimeError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn wrong(field: &str, why: &str) -> DowntimeError {
    DowntimeError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

fn as_store(e: impl std::fmt::Display) -> StoreError {
    StoreError::Query(sqlx::Error::Protocol(e.to_string()))
}

/// `upcoming`, `active`, `ended` or `canceled`.
fn state(d: &Downtime, now: i64) -> &'static str {
    match d.ended_at {
        Some(at) if at < d.starts_at => "canceled",
        Some(_) => "ended",
        None if d.ends_at <= now => "ended",
        None if d.starts_at <= now => "active",
        None => "upcoming",
    }
}

/// When it begins and ends. `was`: the start it has, once it has begun.
fn times(
    starts: Option<&str>,
    ends: &str,
    was: Option<i64>,
    now: i64,
) -> Result<(i64, i64), BTreeMap<String, String>> {
    let mut e = BTreeMap::new();
    let start = match (was, starts) {
        (Some(t), _) => t,
        (None, None) => now,
        (None, Some(text)) => match parse_time(text) {
            Some(t) if t > now + YEAR => {
                e.insert("starts_at".to_owned(), "Choose a time within a year.".to_owned());
                now
            }
            Some(t) => t.max(now),
            None => {
                e.insert("starts_at".to_owned(), "Enter a date and time.".to_owned());
                now
            }
        },
    };
    let why = match parse_time(ends) {
        None => "Enter a date and time.",
        Some(t) if t <= now => "Choose a time that is still to come.",
        Some(t) if t <= start => "It has to end after it begins.",
        Some(t) if t > start + YEAR => "A downtime can last a year at most.",
        Some(t) if e.is_empty() => return Ok((start, t)),
        Some(_) => return Err(e),
    };
    e.insert("ends_at".to_owned(), why.to_owned());
    Err(e)
}

fn check_reason(reason: &str) -> Result<String, &'static str> {
    let reason = reason.trim();
    match reason.chars().count() {
        0 => Err("Say why."),
        1..=500 => Ok(reason.to_owned()),
        _ => Err("Keep it under 500 characters."),
    }
}

/// Everything that is needed to say what a target is and who may use it.
struct Known {
    catalog: Catalog,
    hosts: HashMap<i64, hosts::Host>,
    groups: HashMap<i64, String>,
    members: HashMap<i64, BTreeSet<i64>>,
}

impl Known {
    async fn load(conn: &mut PgConnection, access: &Access) -> Result<Self, StoreError> {
        Ok(Self {
            catalog: Catalog::load(conn).await?,
            hosts: hosts::list(conn).await?.into_iter().map(|h| (h.id, h)).collect(),
            groups: sentinel_store::host_groups::list(conn)
                .await?
                .into_iter()
                .map(|g| (g.id, g.name))
                .collect(),
            members: if access.can_everywhere(Permission::ProblemsAct) {
                HashMap::new()
            } else {
                HostGroups::membership(conn).await.map_err(as_store)?
            },
        })
    }

    fn sees(&self, scope: &Scope, host: i64) -> bool {
        self.hosts
            .get(&host)
            .is_some_and(|h| scope.sees_folder(h.folder_id))
    }

    /// A target as stored, for someone who can see it.
    async fn target(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        t: &TargetInput,
    ) -> Result<Target, DowntimeError> {
        let gone = |what: &str| wrong("targets", &format!("A {what} was not found."));
        let (kind, ref_id, tag_group_id, name) = match t {
            TargetInput::Host { host_id } => {
                let h = self
                    .hosts
                    .get(host_id)
                    .filter(|h| scope.sees_folder(h.folder_id))
                    .ok_or_else(|| gone("host"))?;
                ("host", *host_id, None, h.name.clone())
            }
            TargetInput::Service { service_id } => {
                let s = services::get(conn, *service_id, false)
                    .await?
                    .filter(|s| self.sees(scope, s.host_id))
                    .ok_or_else(|| gone("service"))?;
                let host = self.hosts.get(&s.host_id).map_or("", |h| h.name.as_str());
                ("service", *service_id, None, format!("{host} / {}", s.name))
            }
            TargetInput::Folder { folder_id } => {
                let f = folders::get(conn, *folder_id)
                    .await?
                    .filter(|f| scope.sees_folder(f.id))
                    .ok_or_else(|| gone("folder"))?;
                ("folder", *folder_id, None, f.name)
            }
            TargetInput::Tag { group_id, choice_id } => {
                let c = self
                    .catalog
                    .check(&ConditionInput::Tag {
                        group_id: *group_id,
                        choice_id: *choice_id,
                    })
                    .map_err(|_| gone("tag"))?;
                let ConditionView::Tag { group, choice, .. } = self.catalog.view(&Scope::All, &c) else {
                    return Err(gone("tag"));
                };
                let name = format!("{group}: {}", choice.unwrap_or_default());
                ("tag", *choice_id, Some(*group_id), name)
            }
            TargetInput::HostGroup { host_group_id } => {
                let name = self.groups.get(host_group_id).ok_or_else(|| gone("host group"))?;
                ("host_group", *host_group_id, None, name.clone())
            }
        };
        Ok(Target {
            kind: kind.to_owned(),
            ref_id,
            tag_group_id,
            name,
        })
    }
}

/// A folder and everything below it.
async fn below(conn: &mut PgConnection, folder: Option<i64>) -> Result<Option<Vec<i64>>, StoreError> {
    match folder {
        Some(id) => Ok(Some(sentinel_store::roles::subtree_ids(conn, &[id]).await?)),
        None => Ok(None),
    }
}

/// Hosts of the services that downtimes name.
async fn service_hosts(
    conn: &mut PgConnection,
    targets: impl Iterator<Item = &Target>,
) -> Result<HashMap<i64, (i64, String)>, StoreError> {
    let mut out = HashMap::new();
    let ids: BTreeSet<i64> = targets
        .filter(|t| t.kind == "service")
        .map(|t| t.ref_id)
        .collect();
    for id in ids {
        if let Some(s) = services::get(conn, id, false).await? {
            out.insert(id, (s.host_id, s.name));
        }
    }
    Ok(out)
}

/// Whether someone may see that a target is this very thing. Pure.
fn sees(known: &Known, scope: &Scope, of_service: &HashMap<i64, (i64, String)>, t: &Target) -> bool {
    match t.kind.as_str() {
        _ if scope.is_all() => true,
        "host" => known.sees(scope, t.ref_id),
        "service" => of_service.get(&t.ref_id).is_some_and(|s| known.sees(scope, s.0)),
        "folder" => scope.sees_folder(t.ref_id),
        _ => false,
    }
}

/// A target for someone who may see what it is, or may not. Pure.
fn target_view(t: &Target, shown: bool) -> TargetView {
    TargetView {
        kind: t.kind.clone(),
        id: shown.then_some(t.ref_id),
        group_id: t.tag_group_id.filter(|_| shown),
        name: if shown {
            t.name.clone()
        } else {
            "Something outside your sites".to_owned()
        },
    }
}

/// Whether someone may put this in downtime: they need `problems.act` on
/// every host it can reach. A folder, tag or host group reaches hosts that
/// are yet to come, so those need more than the hosts of today. Pure.
fn may(known: &Known, access: &Access, of_service: &HashMap<i64, (i64, String)>, t: &Target) -> bool {
    let p = Permission::ProblemsAct;
    let host = |id: i64| match known.hosts.get(&id) {
        // Deleted since: nothing left to protect.
        None => access.scope.is_all(),
        Some(_) => known.sees(&access.scope, id) && access.allows_host(p, id, &known.members),
    };
    match t.kind.as_str() {
        "host" => host(t.ref_id),
        "service" => match of_service.get(&t.ref_id) {
            None => access.scope.is_all(),
            Some(s) => host(s.0),
        },
        "folder" => access.can_everywhere(p) && access.scope.sees_folder(t.ref_id),
        "host_group" => {
            access.scope.is_all()
                && match access.reach(p) {
                    Reach::Everywhere => true,
                    Reach::Groups(g) => g.contains(&t.ref_id),
                }
        }
        _ => access.can_everywhere(p) && access.scope.is_all(),
    }
}

/// The hosts (`""`) and services that targets come down to. Pure.
fn wanted(
    targets: &[&Target],
    all: &HashMap<i64, HostFacts>,
    known: &HashSet<i64>,
    of_service: &HashMap<i64, (i64, String)>,
) -> BTreeSet<(i64, String)> {
    let mut out = BTreeSet::new();
    for t in targets {
        let condition = match t.kind.as_str() {
            "host" => {
                if known.contains(&t.ref_id) {
                    out.insert((t.ref_id, String::new()));
                }
                continue;
            }
            "service" => {
                if let Some((host, name)) = of_service.get(&t.ref_id) {
                    out.insert((*host, name.clone()));
                }
                continue;
            }
            "host_group" => {
                out.extend(
                    all.iter()
                        .filter(|(_, f)| f.groups.contains(&t.ref_id))
                        .map(|(h, _)| (*h, String::new())),
                );
                continue;
            }
            "folder" => Condition::Folder {
                folder_id: t.ref_id,
                subfolders: true,
            },
            _ => Condition::Tag {
                group_id: t.tag_group_id.unwrap_or_default(),
                choice_id: t.ref_id,
            },
        };
        out.extend(
            all.iter()
                .filter(|(_, f)| matches(f, std::slice::from_ref(&condition)))
                .map(|(h, _)| (*h, String::new())),
        );
    }
    out
}

/// Works out again which hosts and services the downtimes that go on or are
/// to come hold for: hosts that joined count from now, those that left end
/// now. Takes the lock.
pub async fn refresh(conn: &mut PgConnection, now: i64) -> Result<(), StoreError> {
    store::lock(conn).await?;
    downtime_series::make(conn, None, now).await?;
    let live = store::live(conn, now).await?;
    if live.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = live.iter().map(|d| d.id).collect();
    let targets = store::targets(conn, &ids).await?;
    let of_service = service_hosts(conn, targets.iter().map(|(_, t)| t)).await?;
    let known: HashSet<i64> = hosts::list(conn).await?.into_iter().map(|h| h.id).collect();
    let by_name = |t: &Target| matches!(t.kind.as_str(), "host" | "service");
    let facts = if targets.iter().all(|(_, t)| by_name(t)) {
        HashMap::new()
    } else {
        HostGroups::facts(conn).await.map_err(as_store)?
    };
    let mut held: HashMap<i64, Vec<Cover>> = HashMap::new();
    for c in store::covers(conn, &ids, now).await? {
        held.entry(c.downtime_id).or_default().push(c);
    }
    for d in &live {
        let own: Vec<&Target> = targets
            .iter()
            .filter(|(id, _)| *id == d.id)
            .map(|(_, t)| t)
            .collect();
        let mut missing = wanted(&own, &facts, &known, &of_service);
        let (mut gone, mut begun, mut to_come) = (Vec::new(), Vec::new(), Vec::new());
        for c in held.remove(&d.id).unwrap_or_default() {
            if !missing.remove(&(c.host_id, c.service.clone())) {
                gone.push(c.id);
            } else if c.starts_at <= now {
                if c.ends_at != d.ends_at {
                    begun.push(c.id);
                }
            } else if (c.starts_at, c.ends_at) != (d.starts_at, d.ends_at) {
                to_come.push(c.id);
            }
        }
        if !gone.is_empty() {
            store::end_covers(conn, &gone, now).await?;
        }
        if !begun.is_empty() {
            store::move_covers(conn, &begun, None, d.ends_at).await?;
        }
        if !to_come.is_empty() {
            store::move_covers(conn, &to_come, Some(d.starts_at), d.ends_at).await?;
        }
        if !missing.is_empty() {
            let places: Vec<(i64, String)> = missing.into_iter().collect();
            store::add_covers(conn, d.id, &places, d.starts_at.max(now), d.ends_at).await?;
        }
    }
    Ok(())
}

/// Finds the lines of VPN tunnels, matches hosts again, and lets go of problems people should hear of now,
/// such as those whose downtime is over (#23). `since` is the last time this
/// ran. Returns how many were let go.
pub async fn tick(store_: &Store, since: i64, now: i64) -> Result<usize, StoreError> {
    lines::refresh(store_).await?;
    let mut tx = store_.pool().begin().await?;
    refresh(&mut tx, now).await?;
    let released = telling::settle(&mut tx, None, now).await?;
    store::announce(&mut tx, since, now).await?;
    tx.commit().await?;
    Ok(released.len())
}

/// Runs [`tick`] every 15 seconds, and checks at once what problems wait
/// for.
pub fn spawn(store_: Store, checks: crate::scheduler::Scheduler) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        let mut last = crate::health::now();
        loop {
            every.tick().await;
            let now = crate::health::now();
            match tick(&store_, last, now).await {
                Ok(n) => {
                    last = now;
                    if n > 0 {
                        tracing::info!(problems = n, "problems held back are due to be told");
                    }
                    if let Err(e) = check_awaited(&store_, &checks, now).await {
                        tracing::warn!(error = %e, "checking what problems wait for failed");
                    }
                }
                Err(e) => tracing::warn!(error = %e, "keeping downtimes up to date failed"),
            }
        }
    });
}

async fn check_awaited(
    store_: &Store,
    checks: &crate::scheduler::Scheduler,
    now: i64,
) -> Result<(), StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let mut hosts = telling::waiting(&mut conn, now).await?;
    hosts.extend(sentinel_store::redundancy::awaited_devices(&mut conn).await?);
    hosts.sort_unstable();
    hosts.dedup();
    drop(conn);
    for h in hosts {
        checks.check_now(h).await;
    }
    Ok(())
}

/// The downtimes service, for one person.
#[derive(Debug)]
pub struct Downtimes<'a> {
    /// The database.
    pub store: &'a Store,
    /// What the person may see and do.
    pub access: &'a Access,
    /// Now (Unix seconds).
    pub now: i64,
}

impl Downtimes<'_> {
    /// One page of downtimes, and how many match; only those for something
    /// in `folder` or below it, if one is given.
    pub async fn list(
        &self,
        f: &Filter<'_>,
        folder: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<DowntimeView>, i64), DowntimeError> {
        let mut conn = self.store.pool().acquire().await?;
        let scope = match (self.scope(), below(&mut conn, folder).await?) {
            (Some(mine), Some(there)) => Some(mine.into_iter().filter(|f| there.contains(f)).collect()),
            (mine, there) => mine.or(there),
        };
        let f = Filter {
            scope: scope.as_deref(),
            ..f.clone()
        };
        let (rows, total) = store::page(&mut conn, &f, self.now, limit, offset).await?;
        Ok((self.views(&mut conn, rows).await?, total))
    }

    /// One downtime.
    pub async fn get(&self, id: i64) -> Result<DowntimeView, DowntimeError> {
        let f = Filter {
            id: Some(id),
            ..Filter::default()
        };
        let (mut rows, _) = self.list(&f, None, 1, 0).await?;
        rows.pop().ok_or(DowntimeError::NotFound)
    }

    /// The hosts and services it is or was for (at most 1,000).
    pub async fn places(&self, id: i64) -> Result<Vec<store::Place>, DowntimeError> {
        self.get(id).await?;
        let mut conn = self.store.pool().acquire().await?;
        Ok(store::places(&mut conn, id, self.scope().as_deref(), 1_000).await?)
    }

    fn scope(&self) -> Option<Vec<i64>> {
        match &self.access.scope {
            Scope::All => None,
            Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
        }
    }

    async fn views(
        &self,
        conn: &mut PgConnection,
        rows: Vec<Downtime>,
    ) -> Result<Vec<DowntimeView>, StoreError> {
        let ids: Vec<i64> = rows.iter().map(|d| d.id).collect();
        let targets = store::targets(conn, &ids).await?;
        let known = Known::load(conn, self.access).await?;
        let of_service = service_hosts(conn, targets.iter().map(|(_, t)| t)).await?;
        let sizes: HashMap<i64, (i64, i64)> = store::sizes(conn, &ids, self.scope().as_deref())
            .await?
            .into_iter()
            .map(|(id, h, s)| (id, (h, s)))
            .collect();
        Ok(rows
            .into_iter()
            .map(|d| {
                let own = targets.iter().filter(|(id, _)| *id == d.id).map(|(_, t)| t);
                let state = state(&d, self.now);
                let (hosts, services) = sizes.get(&d.id).copied().unwrap_or_default();
                DowntimeView {
                    id: d.id,
                    state: state.to_owned(),
                    starts_at: rfc3339(d.starts_at),
                    ends_at: rfc3339(d.ends_at),
                    reason: d.reason,
                    by: d.author,
                    created_at: rfc3339(d.created_at),
                    ended_at: d.ended_at.map(rfc3339),
                    ended_by: d.ended_by,
                    series_id: d.series_id,
                    series_day: d.series_day,
                    can_change: matches!(state, "active" | "upcoming")
                        && own.clone().all(|t| may(&known, self.access, &of_service, t)),
                    targets: own
                        .map(|t| target_view(t, sees(&known, &self.access.scope, &of_service, t)))
                        .collect(),
                    hosts,
                    services,
                }
            })
            .collect())
    }

    /// The targets as stored, if this person may put all of them in
    /// downtime.
    async fn check_targets(
        &self,
        conn: &mut PgConnection,
        input: &[TargetInput],
    ) -> Result<Vec<Target>, DowntimeError> {
        if input.is_empty() || input.len() > MAX_TARGETS {
            return Err(wrong("targets", "Choose 1 to 100 things."));
        }
        let known = Known::load(conn, self.access).await?;
        let mut out: Vec<Target> = Vec::new();
        for t in input {
            let t = known.target(conn, &self.access.scope, t).await?;
            if !out.contains(&t) {
                out.push(t);
            }
        }
        self.allowed(conn, &known, &out).await?;
        Ok(out)
    }

    async fn allowed(
        &self,
        conn: &mut PgConnection,
        known: &Known,
        targets: &[Target],
    ) -> Result<(), DowntimeError> {
        let of_service = service_hosts(conn, targets.iter()).await?;
        if targets.iter().all(|t| may(known, self.access, &of_service, t)) {
            Ok(())
        } else {
            Err(DowntimeError::Forbidden)
        }
    }

    /// Plans a downtime.
    pub async fn create(
        &self,
        r: &DowntimeRequest,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<DowntimeView, DowntimeError> {
        let mut e = BTreeMap::new();
        let when = times(r.starts_at.as_deref(), &r.ends_at, None, self.now).unwrap_or_else(|x| {
            e.extend(x);
            (0, 0)
        });
        let reason = check_reason(&r.reason).unwrap_or_else(|why| {
            e.insert("reason".to_owned(), why.to_owned());
            String::new()
        });
        if !e.is_empty() {
            return Err(DowntimeError::Invalid(e));
        }
        let mut tx = self.store.pool().begin().await?;
        store::lock(&mut tx).await?;
        let targets = self.check_targets(&mut tx, &r.targets).await?;
        let id = store::insert(&mut tx, when.0, when.1, &reason, actor).await?;
        store::replace_targets(&mut tx, id, &targets).await?;
        refresh(&mut tx, self.now).await?;
        record(&mut tx, actor, origin, "create", id, when, &reason, &targets).await?;
        tx.commit().await?;
        self.get(id).await
    }

    /// Locks a downtime this person may change.
    async fn open(&self, conn: &mut PgConnection, id: i64) -> Result<(Downtime, Vec<Target>), DowntimeError> {
        self.get(id).await?;
        store::lock(conn).await?;
        let d = store::get(conn, id).await?.ok_or(DowntimeError::NotFound)?;
        let targets: Vec<Target> = store::targets(conn, &[id])
            .await?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let known = Known::load(conn, self.access).await?;
        self.allowed(conn, &known, &targets).await?;
        if !matches!(state(&d, self.now), "active" | "upcoming") {
            return Err(DowntimeError::Over);
        }
        Ok((d, targets))
    }

    /// Changes one that is not over.
    pub async fn update(
        &self,
        id: i64,
        r: &DowntimePatch,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<DowntimeView, DowntimeError> {
        let mut tx = self.store.pool().begin().await?;
        let (d, mut targets) = self.open(&mut tx, id).await?;
        let begun = (d.starts_at <= self.now).then_some(d.starts_at);
        let mut e = BTreeMap::new();
        if begun.is_some() && r.starts_at.is_some() {
            e.insert("starts_at".to_owned(), "It has already begun.".to_owned());
        }
        let (starts, ends) = (rfc3339(d.starts_at), rfc3339(d.ends_at));
        let when = times(
            Some(r.starts_at.as_deref().unwrap_or(&starts)),
            r.ends_at.as_deref().unwrap_or(&ends),
            begun,
            self.now,
        )
        .unwrap_or_else(|x| {
            e.extend(x);
            (0, 0)
        });
        let reason = check_reason(r.reason.as_deref().unwrap_or(&d.reason)).unwrap_or_else(|why| {
            e.insert("reason".to_owned(), why.to_owned());
            String::new()
        });
        if !e.is_empty() {
            return Err(DowntimeError::Invalid(e));
        }
        if let Some(t) = &r.targets {
            targets = self.check_targets(&mut tx, t).await?;
            store::replace_targets(&mut tx, id, &targets).await?;
        }
        store::update(&mut tx, id, when.0, when.1, &reason).await?;
        refresh(&mut tx, self.now).await?;
        telling::settle(&mut tx, None, self.now).await?;
        record(&mut tx, actor, origin, "update", id, when, &reason, &targets).await?;
        tx.commit().await?;
        self.get(id).await
    }

    /// Marks one that began (or was to) at `starts` as ended now.
    async fn close(&self, conn: &mut PgConnection, id: i64, starts: i64, by: &str) -> Result<(), StoreError> {
        let covers: Vec<i64> = store::covers(conn, &[id], self.now)
            .await?
            .iter()
            .map(|c| c.id)
            .collect();
        // One that was canceled keeps what it was for, so that people
        // limited to some sites still find it.
        store::move_covers(conn, &covers, None, self.now.max(starts)).await?;
        store::end(conn, id, self.now, by).await
    }

    /// Ends one now, or cancels one that has not begun. Problems that are
    /// still open are told.
    pub async fn end(&self, id: i64, actor: &Actor, origin: &Origin) -> Result<DowntimeView, DowntimeError> {
        let mut tx = self.store.pool().begin().await?;
        let (d, targets) = self.open(&mut tx, id).await?;
        self.close(&mut tx, id, d.starts_at, &actor.name).await?;
        telling::settle(&mut tx, None, self.now).await?;
        let when = (d.starts_at, d.ends_at);
        record(&mut tx, actor, origin, "end", id, when, &d.reason, &targets).await?;
        tx.commit().await?;
        self.get(id).await
    }
}

#[allow(clippy::too_many_arguments)] // one caller's worth of facts, used thrice
async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    what: &str,
    id: i64,
    (starts, ends): (i64, i64),
    reason: &str,
    targets: &[Target],
) -> Result<(), StoreError> {
    let names: Vec<&str> = targets.iter().map(|t| t.name.as_str()).collect();
    audit::audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action: &format!("downtime.{what}"),
            outcome: Outcome::Success,
            target: Some(("downtime", &id.to_string())),
            detail: json!({
                "about": names, "reason": reason,
                "from": rfc3339(starts), "until": rfc3339(ends),
            }),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000; // 2027-01-15T08:00:00Z

    #[test]
    fn times_are_checked() {
        let t = |s: Option<&str>, e: &str, was| {
            times(s, e, was, NOW).map_err(|e| e.into_keys().collect::<Vec<_>>())
        };
        assert_eq!(t(None, "2027-01-15T10:00:00Z", None), Ok((NOW, NOW + 7_200)));
        // Past: from now.
        assert_eq!(
            t(Some("2027-01-15T07:00:00Z"), "2027-01-15T10:00:00Z", None),
            Ok((NOW, NOW + 7_200))
        );
        assert_eq!(
            t(Some("2027-01-15T10:00:00+01:00"), "2027-01-15T10:00:00Z", None),
            Ok((NOW + 3_600, NOW + 7_200))
        );
        // Begun: the start stays.
        assert_eq!(
            t(
                Some("2027-01-15T09:00:00Z"),
                "2027-01-15T10:00:00Z",
                Some(NOW - 60)
            ),
            Ok((NOW - 60, NOW + 7_200))
        );
        for (s, e, bad) in [
            (Some("soon"), "2027-01-15T10:00:00Z", vec!["starts_at"]),
            (Some("soon"), "later", vec!["ends_at", "starts_at"]),
            (None, "2027-01-15T08:00:00Z", vec!["ends_at"]),
            (
                Some("2027-01-15T10:00:00Z"),
                "2027-01-15T09:00:00Z",
                vec!["ends_at"],
            ),
            (None, "2028-02-15T09:00:00Z", vec!["ends_at"]),
            (
                Some("2028-02-15T09:00:00Z"),
                "2028-02-15T10:00:00Z",
                vec!["ends_at", "starts_at"],
            ),
        ] {
            assert_eq!(
                t(s, e, None),
                Err(bad.into_iter().map(str::to_owned).collect()),
                "{s:?} {e}"
            );
        }
    }

    #[test]
    fn states() {
        let d = |starts_at, ends_at, ended_at| Downtime {
            id: 1,
            starts_at,
            ends_at,
            reason: String::new(),
            author: String::new(),
            created_at: 0,
            ended_at,
            ended_by: None,
            series_id: None,
            series_day: None,
        };
        assert_eq!(state(&d(10, 20, None), 5), "upcoming");
        assert_eq!(state(&d(10, 20, None), 10), "active");
        assert_eq!(state(&d(10, 20, None), 20), "ended");
        assert_eq!(state(&d(10, 20, Some(15)), 16), "ended");
        assert_eq!(state(&d(10, 20, Some(5)), 16), "canceled");
    }
}
