//! Which groups of the directory give what.

use sentinel_directory::{Entry, Kind};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::directory::{self as db, Group, Sync};
use sentinel_store::{StoreError, user_groups};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::people::{give, put_out, record_user_groups, user_groups_now};
use super::{ActiveDirectory, DirectoryError, MOST_PEOPLE};
use crate::roles::{AccessInput, RoleError, Roles};

/// What a group is to give.
#[derive(Debug, Clone, Default)]
pub struct Gives {
    /// Roles and sites.
    pub access: AccessInput,
    /// The user group its people are in too.
    pub user_group_id: Option<i64>,
}

/// Why a group was not added.
#[derive(Debug, thiserror::Error)]
pub enum AddError {
    /// The directory has trouble.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// What was asked cannot be done.
    #[error(transparent)]
    Role(#[from] RoleError),
}

impl From<sqlx::Error> for AddError {
    fn from(e: sqlx::Error) -> Self {
        Self::Role(e.into())
    }
}

impl From<StoreError> for AddError {
    fn from(e: StoreError) -> Self {
        Self::Role(e.into())
    }
}

fn wrong(field: &'static str, why: &str) -> RoleError {
    RoleError::Invalid(field, why.to_owned())
}

async fn check(conn: &mut PgConnection, gives: &Gives) -> Result<(Vec<i64>, Vec<i64>), RoleError> {
    if let Some(id) = gives.user_group_id
        && !user_groups::list(conn).await?.iter().any(|g| g.id == id)
    {
        return Err(wrong("user_group_id", "This user group was not found."));
    }
    Roles::check_exists(conn, &gives.access).await
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    before: Option<&Group>,
    after: Option<&Group>,
) -> Result<(), StoreError> {
    let id = before.or(after).map(|g| g.id).unwrap_or_default();
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "directory_group",
            object_id: &id.to_string(),
            action: match (before, after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before: before.map(|g| json!(g)),
            after: after.map(|g| json!(g)),
        },
    )
    .await?;
    Ok(())
}

impl ActiveDirectory {
    /// The groups that give access.
    pub async fn groups(&self) -> Result<Vec<Group>, StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        db::groups(&mut conn).await
    }

    /// How the sync does, the groups, and how many people each brings.
    pub async fn overview(&self) -> Result<(Sync, Vec<(Group, i64)>, i64), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let counts = db::people(&mut conn).await?;
        let of = |id| counts.iter().find(|(g, _)| *g == id).map_or(0, |(_, n)| *n);
        let groups = db::groups(&mut conn).await?;
        Ok((
            db::sync(&mut conn).await?,
            groups.into_iter().map(|g| (g.clone(), of(g.id))).collect(),
            db::people_in(&mut conn).await?,
        ))
    }

    /// The group or person with this id, checked for use here.
    async fn usable(&self, guid: Uuid) -> Result<Entry, AddError> {
        let read = async {
            let mut c = self.open().await?.connect().await?;
            let found = async {
                let Some(entry) = c.by_guid(guid).await? else {
                    return Ok(None);
                };
                // Better to say so now than to have every sync fail.
                if entry.kind == Kind::Group && entry.refused().is_none() {
                    match c.members(&entry, MOST_PEOPLE).await {
                        Err(sentinel_directory::Error::TooMany(_)) => {
                            return Err(DirectoryError::TooMany(entry.name));
                        }
                        other => drop(other?),
                    }
                }
                Ok(Some(entry))
            }
            .await;
            c.close().await;
            found
        };
        let entry = read
            .await?
            .ok_or_else(|| wrong("guid", "Active Directory does not have this any more."))?;
        match entry.refused() {
            Some(why) => Err(wrong("guid", why).into()),
            None => Ok(entry),
        }
    }

    /// Adds a group or person. Ask for a sync afterwards.
    pub async fn add_group(
        &self,
        guid: Uuid,
        gives: &Gives,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Group, AddError> {
        let entry = self.usable(guid).await?;
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let (roles, scope) = check(&mut tx, gives).await?;
        let mut group = Group {
            id: 0,
            guid: entry.guid,
            kind: match entry.kind {
                Kind::Group => "group",
                Kind::Person => "person",
            }
            .to_owned(),
            name: entry.name.chars().take(256).collect(),
            missing: false,
            user_group_id: gives.user_group_id,
            roles,
            scope,
        };
        group.id = db::insert_group(&mut tx, &group).await.map_err(|e| {
            if e.unique_violation() == Some(db::GROUP_TAKEN) {
                wrong("guid", "This one is already in the list.")
            } else {
                e.into()
            }
        })?;
        record(&mut tx, actor, origin, None, Some(&group)).await?;
        tx.commit().await?;
        Ok(group)
    }

    /// Changes what a group gives; its people have it at once.
    pub async fn change_group(
        &self,
        id: i64,
        gives: &Gives,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Group, RoleError> {
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let mut all = db::groups(&mut tx).await?;
        let (roles, scope) = check(&mut tx, gives).await?;
        let known = all
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or(RoleError::NotFound("The group"))?;
        let before = known.clone();
        known.roles = roles;
        known.scope = scope;
        known.user_group_id = gives.user_group_id;
        let after = known.clone();
        if after == before {
            return Ok(after);
        }
        db::update_group(&mut tx, &after).await?;
        record(&mut tx, actor, origin, Some(&before), Some(&after)).await?;
        let were = user_groups_now(&mut tx).await?;
        for user in db::members(&mut tx, id).await? {
            give(&mut tx, user, &all, actor, origin).await?;
        }
        record_user_groups(&mut tx, &were, actor, origin).await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Takes a group away; its people lose what it gave at once.
    pub async fn remove_group(&self, id: i64, actor: &Actor, origin: &Origin) -> Result<(), RoleError> {
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let mut all = db::groups(&mut tx).await?;
        let at = all
            .iter()
            .position(|g| g.id == id)
            .ok_or(RoleError::NotFound("The group"))?;
        let before = all.remove(at);
        let members = db::members(&mut tx, id).await?;
        let were = user_groups_now(&mut tx).await?;
        db::delete_group(&mut tx, id).await?;
        record(&mut tx, actor, origin, Some(&before), None).await?;
        for user in members {
            if db::memberships(&mut tx, user).await?.is_empty() {
                put_out(&mut tx, user, "no_group", &all, actor, origin).await?;
            } else {
                give(&mut tx, user, &all, actor, origin).await?;
            }
        }
        record_user_groups(&mut tx, &were, actor, origin).await?;
        tx.commit().await?;
        Ok(())
    }
}
