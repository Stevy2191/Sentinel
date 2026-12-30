//! User groups (phase 2, A4): people that alerts go to together, such as
//! the network team. They give no permissions; roles do. Developer notes:
//! `v2/docs/dev/time-periods-and-groups.md`; user-facing:
//! `v2/help/user-groups.md`.

use std::collections::BTreeSet;

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::user_groups::{self as store, NAME_TAKEN};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::alerts::actions::{self, Uses};

/// Most people in one group.
const MAX_MEMBERS: usize = 1_000;

/// What people set.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UserGroupInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it is for (at most 500 characters).
    #[serde(default)]
    pub description: String,
    /// The ids of the people in it (at most 1,000).
    #[serde(default)]
    pub members: Vec<i64>,
}

/// Someone in a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GroupMember {
    /// Account id.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// Their account is turned off, so nothing is sent to them.
    pub disabled: bool,
}

/// A user group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UserGroupView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Who is in it, by name.
    pub members: Vec<GroupMember>,
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum UserGroupError {
    /// No such group.
    #[error("The user group was not found.")]
    NotFound,
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, &'static str),
    /// Another one has this name.
    #[error("Another user group already has this name.")]
    NameTaken,
    /// Something refers to it.
    #[error("This user group is still in use.")]
    InUse,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for UserGroupError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// Every group with its people, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<UserGroupView>, StoreError> {
    let members = store::members(conn).await?;
    Ok(store::list(conn)
        .await?
        .into_iter()
        .map(|g| UserGroupView {
            members: members
                .iter()
                .filter(|m| m.group_id == g.id)
                .map(|m| GroupMember {
                    id: m.user_id,
                    name: m.name.clone(),
                    disabled: m.disabled,
                })
                .collect(),
            id: g.id,
            name: g.name,
            description: g.description,
        })
        .collect())
}

async fn one(conn: &mut PgConnection, id: i64) -> Result<UserGroupView, UserGroupError> {
    list(conn)
        .await?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or(UserGroupError::NotFound)
}

pub(crate) fn recorded(g: &UserGroupView) -> Value {
    let members: Vec<&str> = g.members.iter().map(|m| m.name.as_str()).collect();
    json!({"name": g.name, "description": g.description, "members": members})
}

/// Makes a group (`id` `None`) or changes one.
pub async fn save(
    store_: &Store,
    id: Option<i64>,
    input: &UserGroupInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<UserGroupView, UserGroupError> {
    let mut tx = store_.pool().begin().await?;
    let out = save_in(&mut tx, id, input, actor, origin).await?;
    tx.commit().await?;
    Ok(out)
}

/// [`save`] inside a transaction.
pub(crate) async fn save_in(
    tx: &mut PgConnection,
    id: Option<i64>,
    input: &UserGroupInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<UserGroupView, UserGroupError> {
    let (name, description) = (input.name.trim(), input.description.trim());
    if !(1..=64).contains(&name.chars().count()) {
        return Err(UserGroupError::Invalid(
            "name",
            "Enter a name of 1 to 64 characters.",
        ));
    }
    if description.chars().count() > 500 {
        return Err(UserGroupError::Invalid(
            "description",
            "Keep it under 500 characters.",
        ));
    }
    let members: Vec<i64> = input
        .members
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if members.len() > MAX_MEMBERS {
        return Err(UserGroupError::Invalid("members", "Choose at most 1,000 people."));
    }
    let was = match id {
        None => None,
        Some(id) => Some(one(&mut *tx, id).await?),
    };
    let saved = match id {
        None => store::insert(&mut *tx, name, description).await,
        Some(id) => store::update(&mut *tx, id, name, description).await.map(|()| id),
    };
    let saved = saved.map_err(|e| match e.unique_violation() {
        Some(NAME_TAKEN) => UserGroupError::NameTaken,
        _ => e.into(),
    })?;
    if store::set_members(&mut *tx, saved, &members).await? != members.len() {
        return Err(UserGroupError::Invalid("members", "Someone was not found."));
    }
    let view = one(&mut *tx, saved).await?;
    audit::record_change(
        &mut *tx,
        actor,
        origin,
        &Change {
            object_type: "user_group",
            object_id: &saved.to_string(),
            action: if was.is_some() {
                ChangeAction::Update
            } else {
                ChangeAction::Create
            },
            before: was.as_ref().map(recorded),
            after: Some(recorded(&view)),
        },
    )
    .await?;
    Ok(view)
}

/// Deletes a group nothing refers to.
pub async fn delete(store_: &Store, id: i64, actor: &Actor, origin: &Origin) -> Result<(), UserGroupError> {
    let mut tx = store_.pool().begin().await?;
    let was = one(&mut tx, id).await?;
    for used in [Uses::UserGroup(id), Uses::OnCall(id)] {
        if actions::using(&mut tx, &used).await?.is_some() {
            return Err(UserGroupError::InUse);
        }
    }
    store::delete(&mut tx, id).await.map_err(|e| {
        if e.foreign_key_violation() {
            UserGroupError::InUse
        } else {
            e.into()
        }
    })?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "user_group",
            object_id: &id.to_string(),
            action: ChangeAction::Delete,
            before: Some(recorded(&was)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
