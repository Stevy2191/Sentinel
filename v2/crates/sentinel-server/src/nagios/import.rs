//! Looking at an import and doing it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use sentinel_nagios::Input;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin};
use sentinel_store::{Store, StoreError, folders, locks, nagios as store, time_periods as periods};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use super::plan::{self, ImportRequest, Outcome, PlanView, World};
use crate::access::Access;
use crate::dependencies;
use crate::host_groups::{HostGroupError, HostGroupInput, HostGroups};
use crate::hosts::{HostError, Hosts};
use crate::parents::{self, RelativesRequest};
use crate::secrets::KeyRing;
use crate::services::{ServiceError, Services};
use crate::time_periods::{TimePeriodError, TimePeriods};
use crate::user_groups::{self, UserGroupError, UserGroupInput};

/// Most files at once.
const MAX_FILES: usize = 2_000;
/// Most hosts and services at once.
const MAX_THINGS: usize = 50_000;

/// Why an import was refused.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// It would do something else than the person looked at.
    #[error("Something changed since you looked. Look at it again before importing.")]
    Stale,
    /// Something could not be made after all: (what, why).
    #[error("{0} could not be made, so nothing was imported. {1}")]
    Failed(String, String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ImportError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// Imports, for the API.
#[derive(Debug, Clone)]
pub struct Import {
    store: Store,
    keys: Arc<KeyRing>,
}

async fn world(conn: &mut PgConnection) -> Result<World, StoreError> {
    Ok(World {
        hosts: store::hosts(conn).await?,
        services: store::services(conn).await?,
        people: store::people(conn).await?,
        host_groups: sentinel_store::host_groups::list(conn)
            .await?
            .into_iter()
            .map(|g| g.name)
            .collect(),
        user_groups: sentinel_store::user_groups::list(conn)
            .await?
            .into_iter()
            .map(|g| g.name)
            .collect(),
        mibs: None,
        time_periods: periods::list(conn, jiff::Timestamp::now().as_second())
            .await?
            .into_iter()
            .map(|p| p.name)
            .collect(),
    })
}

/// Names what the person looked at. Everything counts: the plan says what
/// happens, the files and choices what it is made of.
fn id_of(request: &ImportRequest, view: &PlanView) -> Result<String, ImportError> {
    let mut h = Sha256::new();
    for part in [serde_json::to_vec(request), serde_json::to_vec(view)] {
        let part = part.map_err(|e| ImportError::Failed("The plan".to_owned(), e.to_string()))?;
        h.update(part.len().to_be_bytes());
        h.update(&part);
    }
    Ok(h.finalize().iter().take(16).fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

fn host_failed(name: &str, e: HostError) -> ImportError {
    match e {
        HostError::Store(e) => e.into(),
        e => ImportError::Failed(format!("The host {name}"), e.to_string()),
    }
}

impl Import {
    /// On this database.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self { store, keys }
    }

    /// What the import would do.
    pub async fn preview(&self, request: &ImportRequest) -> Result<PlanView, ImportError> {
        let mut conn = self.store.pool().acquire().await?;
        self.plan(&mut conn, request).await
    }

    async fn plan(&self, conn: &mut PgConnection, request: &ImportRequest) -> Result<PlanView, ImportError> {
        if request.files.is_empty() {
            return Err(ImportError::Invalid(
                "files",
                "Choose at least one file.".to_owned(),
            ));
        }
        if request.files.len() > MAX_FILES {
            return Err(ImportError::Invalid(
                "files",
                "Choose 2,000 files at most.".to_owned(),
            ));
        }
        let all = folders::list(conn).await?;
        let known = |id: &i64| all.iter().any(|f| f.id == *id);
        let c = &request.choices;
        if !known(&c.folder_id) || !c.folders.values().all(known) {
            return Err(ImportError::Invalid(
                "folder_id",
                "The folder was not found.".to_owned(),
            ));
        }
        let mut world = world(conn).await?;
        // Without it, only values given in numbers come over.
        world.mibs = crate::mibs::current(&self.store).await.ok();
        // Reading takes a moment with a large setup; let others go on.
        let asked = request.clone();
        let mut view = tokio::task::spawn_blocking(move || {
            let files: Vec<Input<'_>> = asked
                .files
                .iter()
                .map(|f| Input {
                    name: &f.name,
                    text: &f.text,
                })
                .collect();
            let config = sentinel_nagios::load(&files);
            if config.hosts.len() + config.services.len() > MAX_THINGS {
                return None;
            }
            Some(plan::plan(&config, &asked.choices, &world))
        })
        .await
        .map_err(|e| ImportError::Failed("The plan".to_owned(), e.to_string()))?
        .ok_or_else(|| {
            ImportError::Invalid(
                "files",
                "There are more than 50,000 hosts and services in it.".to_owned(),
            )
        })?;
        view.preview_id = id_of(request, &view)?;
        Ok(view)
    }

    /// Does the import, all or nothing, when it still comes to what
    /// `preview_id` names. The caller has checked that the person may edit
    /// everything.
    pub async fn run(
        &self,
        access: &Access,
        request: &ImportRequest,
        preview_id: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<PlanView, ImportError> {
        let mut tx = self.store.pool().begin().await?;
        folders::lock_tree(&mut tx).await?;
        let mut view = self.plan(&mut tx, request).await?;
        if view.preview_id != preview_id {
            return Err(ImportError::Stale);
        }
        // All locks before the first audit entry (see `locks`). What is here
        // already goes first, as a change of a host holds the host, then tags.
        let hosts: Vec<i64> = view.hosts.iter().filter_map(|h| h.host_id).collect();
        let services: Vec<i64> = view
            .hosts
            .iter()
            .flat_map(|h| h.services.iter().filter_map(|s| s.id))
            .collect();
        store::hold(&mut tx, &hosts, &services).await?;
        locks::configuration(&mut tx).await?;
        self.hosts(&mut tx, access, &mut view, actor, origin).await?;
        self.services(&mut tx, &mut view, actor, origin).await?;
        self.groups(&mut tx, &view, actor, origin).await?;
        let c = &view.counts;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "hosts.nagios_import",
                outcome: audit::Outcome::Success,
                target: None,
                detail: json!({
                    "hosts": c.hosts_new,
                    "hosts_existing": c.hosts_existing,
                    "services": c.services_new,
                    "services_left": c.services_waiting + c.services_out,
                    "preview_id": view.preview_id,
                }),
            },
        )
        .await?;
        tx.commit().await?;
        view.applied = true;
        Ok(view)
    }

    async fn hosts(
        &self,
        tx: &mut PgConnection,
        access: &Access,
        view: &mut PlanView,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ImportError> {
        let maker = Hosts::new(self.store.clone());
        for h in &mut view.hosts {
            if let (Some(new), Some(folder)) = (h.make.take(), h.folder_id) {
                let made = maker
                    .create_in(&mut *tx, access, folder, &new.input, actor, origin)
                    .await
                    .map_err(|e| host_failed(&h.name, e))?;
                for (key, value) in &new.settings {
                    let value: Value = json!(value);
                    Hosts::set_setting_in(&mut *tx, &access.scope, made.id, (key, &value), actor, origin)
                        .await
                        .map_err(|e| host_failed(&h.name, e))?;
                }
                if h.alerts_off {
                    parents::set_alerts_in(&mut *tx, made.id, false, actor, origin)
                        .await
                        .map_err(|e| ImportError::Failed(format!("The host {}", h.name), e.to_string()))?;
                }
                h.host_id = Some(made.id);
            }
            if let Some(id) = h.host_id {
                store::link(&mut *tx, (&h.name, None), id, None).await?;
            }
        }
        // Once all are there.
        let ids: HashMap<&str, i64> = view
            .hosts
            .iter()
            .filter_map(|h| Some((h.name.as_str(), h.host_id?)))
            .collect();
        for h in view.hosts.iter().filter(|h| !h.parents.is_empty()) {
            let Some(id) = h.host_id else { continue };
            let wanted = RelativesRequest {
                parents: Some(
                    h.parents
                        .iter()
                        .filter_map(|p| ids.get(p.as_str()).copied())
                        .collect(),
                ),
                children: None,
            };
            parents::set_in(&mut *tx, &access.scope, id, &wanted, actor, origin)
                .await
                .map_err(|e| ImportError::Failed(format!("What {} is behind", h.name), e.to_string()))?;
        }
        Ok(())
    }

    async fn services(
        &self,
        tx: &mut PgConnection,
        view: &mut PlanView,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ImportError> {
        let maker = Services::new(self.store.clone(), self.keys.clone());
        for h in &mut view.hosts {
            let Some(host) = h.host_id else { continue };
            for s in &mut h.services {
                if let Some(input) = s.make.take() {
                    let what = || format!("{} on {}", s.name, h.name);
                    let made = maker
                        .create_in(&mut *tx, host, &input, actor, origin)
                        .await
                        .map_err(|e| match e {
                            ServiceError::Store(e) => e.into(),
                            ServiceError::Invalid(fields) => ImportError::Failed(
                                what(),
                                fields.into_values().collect::<Vec<_>>().join(" "),
                            ),
                            e => ImportError::Failed(what(), e.to_string()),
                        })?;
                    s.id = Some(made.id);
                }
                if let Some(id) = s.id {
                    store::link(&mut *tx, (&h.name, Some(&s.name)), host, Some(id)).await?;
                }
            }
        }
        let ids: HashMap<(&str, &str), i64> = view
            .hosts
            .iter()
            .flat_map(|h| {
                h.services
                    .iter()
                    .filter_map(|s| Some(((h.name.as_str(), s.name.as_str()), s.id?)))
            })
            .collect();
        for s in view.hosts.iter().flat_map(|h| &h.services) {
            let (Some(id), false) = (s.id, s.needs.is_empty()) else {
                continue;
            };
            let on: Vec<i64> = s
                .needs
                .iter()
                .filter_map(|(h, n)| ids.get(&(h.as_str(), n.as_str())).copied())
                .collect();
            dependencies::set_in(&mut *tx, &crate::access::Scope::All, id, &on, actor, origin)
                .await
                .map_err(|e| ImportError::Failed(format!("What {} depends on", s.name), e.to_string()))?;
        }
        Ok(())
    }

    async fn groups(
        &self,
        tx: &mut PgConnection,
        view: &PlanView,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ImportError> {
        let ids: HashMap<&str, i64> = view
            .hosts
            .iter()
            .filter_map(|h| Some((h.name.as_str(), h.host_id?)))
            .collect();
        for g in view.host_groups.iter().filter(|g| g.outcome == Outcome::New) {
            let mut hosts: Vec<i64> = g
                .members
                .iter()
                .filter_map(|h| ids.get(h.as_str()).copied())
                .collect();
            hosts.sort_unstable();
            hosts.dedup();
            let input = HostGroupInput {
                name: g.name.clone(),
                description: g.description.clone(),
                conditions: Vec::new(),
                hosts,
            };
            HostGroups::new(self.store.clone())
                .create_in(&mut *tx, &crate::access::Scope::All, &input, actor, origin)
                .await
                .map_err(|e| match e {
                    HostGroupError::Store(e) => e.into(),
                    e => ImportError::Failed(format!("The host group {}", g.name), e.to_string()),
                })?;
        }
        for g in view.user_groups.iter().filter(|g| g.outcome == Outcome::New) {
            let input = UserGroupInput {
                name: g.name.clone(),
                description: g.description.clone(),
                members: g.ids.clone(),
            };
            user_groups::save_in(&mut *tx, None, &input, actor, origin)
                .await
                .map_err(|e| match e {
                    UserGroupError::Store(e) => e.into(),
                    e => ImportError::Failed(format!("The user group {}", g.name), e.to_string()),
                })?;
        }
        let maker = TimePeriods {
            store: &self.store,
            now: jiff::Timestamp::now().as_second(),
        };
        for p in &view.time_periods {
            if let Some(input) = &p.make {
                maker
                    .save_in(&mut *tx, None, input, actor, origin)
                    .await
                    .map_err(|e| match e {
                        TimePeriodError::Store(e) => e.into(),
                        e => ImportError::Failed(format!("The time period {}", p.name), e.to_string()),
                    })?;
            }
        }
        Ok(())
    }
}
