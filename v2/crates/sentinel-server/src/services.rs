//! Services: the checks on a host (task D5b). Adding, editing, pausing and
//! removing them, with their settings checked by the probe they use, every
//! change in the audit log and change history, and the latest result.
//! Developer notes: `v2/docs/dev/services.md`; user-facing:
//! `v2/help/services.md`.

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::services::{self, NAME_TAKEN, Service};
use sentinel_store::{Store, StoreError, hosts, problems};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::hosts::HostState;
use crate::probes::{ParamErrors, check_params};
use crate::scheduler::ProbeKind;

/// What runs a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// Ping.
    Icmp,
    /// TCP port.
    Tcp,
    /// Website (D6).
    Http,
    /// TLS certificate (D6).
    Tls,
    /// DNS lookup (D7).
    Dns,
    /// Domain expiry (D7).
    Domain,
    /// Reports in by itself (D8); never polled.
    Push,
}

impl ServiceKind {
    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Icmp => "icmp",
            Self::Tcp => "tcp",
            Self::Http => "http",
            Self::Tls => "tls",
            Self::Dns => "dns",
            Self::Domain => "domain",
            Self::Push => "push",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        serde_json::from_value(Value::String(word.to_owned())).ok()
    }
}

/// The latest result of a check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CheckStatus {
    /// `OK`, `WARNING`, `CRITICAL`, `UNKNOWN` (host checks: `UP`, `DOWN`,
    /// `UNREACHABLE`).
    pub state: String,
    /// `soft` (still confirming) or `hard`.
    pub state_type: String,
    /// What the check said.
    pub output: String,
    /// When it last ran (RFC 3339, UTC).
    pub last_check: Option<String>,
}

/// A service as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ServiceView {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Name, unique on the host.
    pub name: String,
    /// What runs it.
    pub kind: ServiceKind,
    /// Probe settings (see the Help article of the check).
    #[schema(value_type = Object)]
    pub params: Value,
    /// Enabled, disabled or paused.
    pub state: HostState,
    /// Why it was disabled or paused.
    pub state_note: String,
    /// The latest result; `None` until it has run (PENDING).
    pub status: Option<CheckStatus>,
}

/// A new service.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ServiceInput {
    /// Name (1 to 128 characters, unique on the host in any case).
    pub name: String,
    /// What runs it. Cannot be changed later.
    pub kind: ServiceKind,
    /// Probe settings; `{}` takes every default.
    #[serde(default = "empty")]
    #[schema(value_type = Object)]
    pub params: Value,
}

/// A service's editable fields.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ServiceUpdate {
    /// Name.
    pub name: String,
    /// Probe settings (replaces them all).
    #[serde(default = "empty")]
    #[schema(value_type = Object)]
    pub params: Value,
}

fn empty() -> Value {
    json!({})
}

/// Why a service change failed.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// No such service or host (or not in the caller's scope).
    #[error("The service was not found.")]
    NotFound,
    /// Fields are wrong (field -> message; settings are `params.<key>`).
    #[error("Some fields need attention.")]
    Invalid(ParamErrors),
    /// The host already has a service by this name.
    #[error("This host already has a service with this name.")]
    NameTaken,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ServiceError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn taken(e: StoreError) -> ServiceError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        ServiceError::NameTaken
    } else {
        e.into()
    }
}

fn check_name(name: &str, errors: &mut ParamErrors) -> String {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 128 {
        errors.insert(
            "name".to_owned(),
            "Enter a name of 1 to 128 characters.".to_owned(),
        );
    } else if name.chars().any(char::is_control) {
        errors.insert(
            "name".to_owned(),
            "The name cannot contain control characters.".to_owned(),
        );
    }
    name
}

fn check_settings(kind: ServiceKind, params: &Value, errors: &mut ParamErrors) {
    let result = match ProbeKind::parse(kind.as_str()) {
        Some(probe) => check_params(probe, params),
        // push: settings arrive with D8.
        None if params.is_object() => Ok(()),
        None => Err(ParamErrors::from([(
            String::new(),
            "Settings must be an object.".to_owned(),
        )])),
    };
    if let Err(e) = result {
        for (k, v) in e {
            let key = if k.is_empty() {
                "params".to_owned()
            } else {
                format!("params.{k}")
            };
            errors.insert(key, v);
        }
    }
}

/// The service operations.
#[derive(Debug, Clone)]
pub struct Services {
    store: Store,
}

impl Services {
    /// Over this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    async fn host_in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        host_id: i64,
        lock: bool,
    ) -> Result<(), ServiceError> {
        hosts::get(conn, host_id, lock)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .map(|_| ())
            .ok_or(ServiceError::NotFound)
    }

    async fn service_in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        lock: bool,
    ) -> Result<Service, ServiceError> {
        let s = services::get(conn, id, lock)
            .await?
            .ok_or(ServiceError::NotFound)?;
        Self::host_in_scope(conn, scope, s.host_id, false).await?;
        Ok(s)
    }

    async fn view(conn: &mut sqlx::PgConnection, s: Service) -> Result<ServiceView, ServiceError> {
        let status = services::statuses(conn, s.host_id)
            .await?
            .into_iter()
            .find(|(name, ..)| *name == s.name)
            .map(|(_, state, state_type, output, last_check)| CheckStatus {
                state,
                state_type,
                output,
                last_check,
            });
        Ok(to_view(s, status))
    }

    /// A host's services, by name, with their latest results.
    pub async fn list(&self, scope: &Scope, host_id: i64) -> Result<Vec<ServiceView>, ServiceError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::host_in_scope(&mut conn, scope, host_id, false).await?;
        let statuses = services::statuses(&mut conn, host_id).await?;
        Ok(services::for_host(&mut conn, host_id)
            .await?
            .into_iter()
            .map(|s| {
                let status = statuses.iter().find(|(name, ..)| *name == s.name).map(
                    |(_, state, state_type, output, last_check)| CheckStatus {
                        state: state.clone(),
                        state_type: state_type.clone(),
                        output: output.clone(),
                        last_check: last_check.clone(),
                    },
                );
                to_view(s, status)
            })
            .collect())
    }

    /// One service.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<ServiceView, ServiceError> {
        let mut conn = self.store.pool().acquire().await?;
        let s = Self::service_in_scope(&mut conn, scope, id, false).await?;
        Self::view(&mut conn, s).await
    }

    /// Adds a service to a host.
    pub async fn create(
        &self,
        scope: &Scope,
        host_id: i64,
        input: &ServiceInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let mut errors = ParamErrors::new();
        let name = check_name(&input.name, &mut errors);
        check_settings(input.kind, &input.params, &mut errors);
        if !errors.is_empty() {
            return Err(ServiceError::Invalid(errors));
        }
        let mut tx = self.store.pool().begin().await?;
        Self::host_in_scope(&mut tx, scope, host_id, true).await?;
        let id = services::insert(&mut tx, host_id, &name, input.kind.as_str(), &input.params)
            .await
            .map_err(taken)?;
        let s = services::get(&mut tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut tx, s).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Renames a service or changes its settings. A rename keeps its
    /// results, problems and graphs.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &ServiceUpdate,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        let kind = ServiceKind::parse(&s.kind).ok_or(ServiceError::NotFound)?;
        let mut errors = ParamErrors::new();
        let name = check_name(&input.name, &mut errors);
        check_settings(kind, &input.params, &mut errors);
        if !errors.is_empty() {
            return Err(ServiceError::Invalid(errors));
        }
        if name == s.name && input.params == s.params {
            return Self::view(&mut tx, s).await;
        }
        let host_id = s.host_id;
        let old_name = s.name.clone();
        let before = Self::view(&mut tx, s).await?;
        services::update(&mut tx, id, &name, &input.params)
            .await
            .map_err(taken)?;
        if name != old_name {
            services::rename_history(&mut tx, host_id, &old_name, &name).await?;
        }
        let s = services::get(&mut tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut tx, s).await?;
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

    /// Enables, disables or pauses a service. Pausing or disabling closes
    /// its open problems with a note and drops its latest result (#30).
    pub async fn set_state(
        &self,
        scope: &Scope,
        id: i64,
        state: HostState,
        note: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let note = note.trim();
        if note.chars().count() > 500 {
            return Err(ServiceError::Invalid(ParamErrors::from([(
                "note".to_owned(),
                "At most 500 characters.".to_owned(),
            )])));
        }
        let note = if state == HostState::Enabled { "" } else { note };
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        let word = match state {
            HostState::Enabled => "enabled",
            HostState::Disabled => "disabled",
            HostState::Paused => "paused",
        };
        if s.state == word && s.state_note == note {
            return Self::view(&mut tx, s).await;
        }
        let (host_id, name, was) = (s.host_id, s.name.clone(), s.state.clone());
        let before = Self::view(&mut tx, s).await?;
        services::set_state(&mut tx, id, word, note).await?;
        if state != HostState::Enabled && was != word {
            let why = match (state, note.is_empty()) {
                (HostState::Paused, true) => "Service paused".to_owned(),
                (HostState::Paused, false) => format!("Service paused: {note}"),
                (_, true) => "Service disabled".to_owned(),
                (_, false) => format!("Service disabled: {note}"),
            };
            problems::close_service(&mut tx, host_id, &name, &why).await?;
            problems::clear_service_status(&mut tx, host_id, &name).await?;
        }
        let s = services::get(&mut tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut tx, s).await?;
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

    /// Removes a service: its open problems close ("Service removed"), its
    /// latest result and graphs go. Closed problems stay in the history.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        let (host_id, name) = (s.host_id, s.name.clone());
        let before = Self::view(&mut tx, s).await?;
        problems::close_service(&mut tx, host_id, &name, "Service removed").await?;
        problems::clear_service_status(&mut tx, host_id, &name).await?;
        services::forget_series(&mut tx, host_id, &name).await?;
        services::delete(&mut tx, id).await?;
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
}

fn to_view(s: Service, status: Option<CheckStatus>) -> ServiceView {
    ServiceView {
        id: s.id,
        host_id: s.host_id,
        name: s.name,
        kind: ServiceKind::parse(&s.kind).unwrap_or(ServiceKind::Push),
        params: s.params,
        state: match s.state.as_str() {
            "disabled" => HostState::Disabled,
            "paused" => HostState::Paused,
            _ => HostState::Enabled,
        },
        state_note: s.state_note,
        status,
    }
}

async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<&ServiceView>,
    after: Option<&ServiceView>,
) -> Result<(), ServiceError> {
    // The latest result is not configuration: keep it out of the history.
    let clean = |v: &ServiceView| {
        let mut j = json!(v);
        if let Some(o) = j.as_object_mut() {
            o.remove("status");
        }
        j
    };
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "service",
            object_id: &id.to_string(),
            action,
            before: before.map(clean),
            after: after.map(clean),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_settings_are_checked() {
        let mut e = ParamErrors::new();
        assert_eq!(check_name("  SSH  ", &mut e), "SSH");
        check_name("", &mut e);
        check_settings(ServiceKind::Tcp, &json!({"port": 70000, "colour": "red"}), &mut e);
        check_settings(ServiceKind::Push, &json!([]), &mut e);
        assert_eq!(
            e.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["name", "params", "params.colour", "params.port"]
        );
        for k in [
            ServiceKind::Icmp,
            ServiceKind::Tcp,
            ServiceKind::Http,
            ServiceKind::Tls,
            ServiceKind::Dns,
            ServiceKind::Domain,
            ServiceKind::Push,
        ] {
            assert_eq!(ServiceKind::parse(k.as_str()), Some(k));
        }
    }
}
