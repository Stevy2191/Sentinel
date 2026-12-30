//! Which Entra groups give what, and letting people in by them.
//!
//! An account's roles and sites come from its groups alone and are brought
//! up to date at every sign-in, and at once when a group changes here.

use sentinel_store::audit::{self, Actor, ActorKind, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::directory;
use sentinel_store::microsoft::{self as db, Group};
use sentinel_store::roles;
use sentinel_store::users::{self, USERNAME_TAKEN, User};
use serde_json::json;
use sqlx::PgConnection;

use super::{Microsoft, MicrosoftError, Person};
use crate::accounts::valid_username;
use crate::roles::{AccessInput, RoleError, Roles};

/// A group as given by a person.
#[derive(Debug, Clone, Default)]
pub struct GroupInput {
    /// Object id in Entra.
    pub object_id: String,
    /// Name.
    pub name: String,
    /// Roles and sites.
    pub access: AccessInput,
}

/// Someone who may sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// This account.
    Yes(User),
    /// An administrator turned the account off here.
    Disabled,
    /// Locked after too many wrong codes for Sentinel's own second step.
    Locked,
}

/// Whether text is an object, tenant or application id.
pub fn is_guid(text: &str) -> bool {
    text.len() == 36 && uuid::Uuid::try_parse(text).is_ok()
}

fn check(input: &GroupInput) -> Result<(String, String), RoleError> {
    let object_id = input.object_id.trim().to_ascii_lowercase();
    if !is_guid(&object_id) {
        return Err(RoleError::Invalid(
            "object_id",
            "Enter the object ID, such as 3f0a7c1e-52b8-4d6f-9c3a-1b2c3d4e5f60.".to_owned(),
        ));
    }
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
        return Err(RoleError::Invalid(
            "name",
            "Use 1 to 128 characters for the name.".to_owned(),
        ));
    }
    Ok((object_id, name))
}

fn taken(e: sentinel_store::StoreError) -> RoleError {
    if e.unique_violation() == Some(db::GROUP_TAKEN) {
        RoleError::Invalid("object_id", "This group is already in the list.".to_owned())
    } else {
        e.into()
    }
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    before: Option<&Group>,
    after: Option<&Group>,
) -> Result<(), RoleError> {
    let id = before.or(after).map(|g| g.id).unwrap_or_default();
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "microsoft_group",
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

/// Gives an account what its groups give now. In none any more, it has no
/// role left, so it is signed out and its API tokens stop.
async fn bring_up_to_date(
    conn: &mut PgConnection,
    user: i64,
    all: &[Group],
    actor: &Actor,
    origin: &Origin,
) -> Result<(), sentinel_store::StoreError> {
    let mine = db::memberships(conn, user).await?;
    let (role_ids, mut scope) = db::together(all.iter().filter(|g| mine.contains(&g.id)));
    let Some(before) = roles::user_access(conn, user).await? else {
        return Ok(());
    };
    if role_ids.is_empty() {
        // No sites would mean everywhere.
        scope.clone_from(&before.scope);
    }
    if db::has(&before, &role_ids, &scope) {
        return Ok(());
    }
    roles::set_user_access(conn, user, &role_ids, &scope).await?;
    let Some(after) = roles::user_access(conn, user).await? else {
        return Ok(());
    };
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "user_access",
            object_id: &user.to_string(),
            action: ChangeAction::Update,
            before: Some(crate::roles::access_json(&before)),
            after: Some(crate::roles::access_json(&after)),
        },
    )
    .await?;
    Ok(())
}

/// The sign-in name for a name at Microsoft: what Sentinel does not take
/// (guests have `#`) becomes a dot.
pub(crate) fn sentinel_name(username: &str) -> Option<String> {
    let name: String = username
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-') {
                c
            } else {
                '.'
            }
        })
        .skip_while(|c| !c.is_ascii_alphanumeric())
        .take(64)
        .collect();
    valid_username(&name).then_some(name)
}

impl Microsoft {
    /// The groups that give access.
    pub async fn groups(&self) -> Result<Vec<Group>, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(db::groups(&mut conn).await?)
    }

    /// Adds a group.
    pub async fn add_group(
        &self,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Group, RoleError> {
        let (object_id, name) = check(input)?;
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let (roles, scope) = Roles::check_exists(&mut tx, &input.access).await?;
        let id = db::insert_group(&mut tx, &object_id, &name, &roles, &scope)
            .await
            .map_err(taken)?;
        let group = Group {
            id,
            object_id,
            name,
            roles,
            scope,
        };
        record(&mut tx, actor, origin, None, Some(&group)).await?;
        tx.commit().await?;
        Ok(group)
    }

    /// Changes a group; its members have the new roles and sites at once.
    pub async fn change_group(
        &self,
        id: i64,
        input: &GroupInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Group, RoleError> {
        let (object_id, name) = check(input)?;
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        let mut all = db::groups(&mut tx).await?;
        let known = all
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or(RoleError::NotFound("The group"))?;
        let (roles, scope) = Roles::check_exists(&mut tx, &input.access).await?;
        let before = known.clone();
        *known = Group {
            id,
            object_id,
            name,
            roles,
            scope,
        };
        let after = known.clone();
        if after == before {
            return Ok(after);
        }
        db::update_group(&mut tx, &after).await.map_err(taken)?;
        record(&mut tx, actor, origin, Some(&before), Some(&after)).await?;
        for user in db::members(&mut tx, id).await? {
            // Another group there: who was in the old one is not known to
            // be in this one.
            if after.object_id != before.object_id {
                let mut left = db::memberships(&mut tx, user).await?;
                left.retain(|g| *g != id);
                db::set_memberships(&mut tx, user, &left).await?;
            }
            bring_up_to_date(&mut tx, user, &all, actor, origin).await?;
        }
        tx.commit().await?;
        Ok(after)
    }

    /// Takes a group away; its members lose what it gave at once.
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
        db::delete_group(&mut tx, id).await?;
        record(&mut tx, actor, origin, Some(&before), None).await?;
        for user in members {
            bring_up_to_date(&mut tx, user, &all, actor, origin).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The groups here that give this person access.
    pub async fn groups_of(&self, person: &Person) -> Result<Vec<Group>, RoleError> {
        let mut all = self.groups().await?;
        all.retain(|g| person.is_in(g));
        Ok(all)
    }

    /// Lets someone in by their groups, with an account that is made the
    /// first time. Every outcome is audited.
    pub async fn admit(&self, person: &Person, origin: &Origin) -> Result<Admitted, MicrosoftError> {
        let mut tx = self.store.pool().begin().await?;
        directory::lock(&mut tx).await?;
        db::lock(&mut tx).await?;
        if let Some(admitted) = in_directory(&mut tx, person, origin).await? {
            tx.commit().await?;
            return admitted;
        }
        let all = db::groups(&mut tx).await?;
        let mine: Vec<i64> = all.iter().filter(|g| person.is_in(g)).map(|g| g.id).collect();
        let known = db::find_user(&mut tx, &person.external_id).await?;
        let mut actor = Actor {
            kind: ActorKind::User,
            id: known,
            name: person.username.chars().take(128).collect(),
        };

        if mine.is_empty() {
            if let Some(user) = known {
                db::set_memberships(&mut tx, user, &[]).await?;
                bring_up_to_date(&mut tx, user, &all, &actor, origin).await?;
            }
            let (reason, why) = if person.too_many_groups {
                (
                    "too_many_groups",
                    "You are in more groups than Microsoft can tell Sentinel about. Ask an \
                     administrator to limit the application to its assigned groups.",
                )
            } else {
                (
                    "no_group",
                    "Your Microsoft account has no access to Sentinel. Ask an administrator to add you.",
                )
            };
            signed_in(&mut tx, &actor, origin, Outcome::Denied, reason, person).await?;
            tx.commit().await?;
            return Err(MicrosoftError::NoAccess(why.to_owned()));
        }

        let user = match known {
            Some(id) => id,
            None => {
                let name = sentinel_name(&person.username).unwrap_or_else(|| person.object_id.clone());
                // A name that is taken must not end the transaction: the
                // refusal is audited in it.
                let mut attempt = sqlx::Acquire::begin(&mut *tx)
                    .await
                    .map_err(sentinel_store::StoreError::from)?;
                let made = db::insert_user(&mut attempt, &person.external_id, &name, &person.name).await;
                match made {
                    Ok(id) => {
                        attempt.commit().await.map_err(sentinel_store::StoreError::from)?;
                        id
                    }
                    Err(e) if e.unique_violation() == Some(USERNAME_TAKEN) => {
                        attempt
                            .rollback()
                            .await
                            .map_err(sentinel_store::StoreError::from)?;
                        signed_in(&mut tx, &actor, origin, Outcome::Denied, "name_taken", person).await?;
                        tx.commit().await?;
                        return Err(MicrosoftError::NameTaken(name));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        };
        db::refresh_user(&mut tx, user, &person.name, person.email.as_deref()).await?;
        db::set_sid(&mut tx, user, person.windows_sid.as_deref()).await?;
        db::set_memberships(&mut tx, user, &mine).await?;
        if known.is_none() {
            actor.id = Some(user);
            let made = users::get(&mut tx, user).await?;
            audit::record_change(
                &mut tx,
                &actor,
                origin,
                &Change {
                    object_type: "user",
                    object_id: &user.to_string(),
                    action: ChangeAction::Create,
                    before: None,
                    after: Some(json!(made)),
                },
            )
            .await?;
        }
        bring_up_to_date(&mut tx, user, &all, &actor, origin).await?;
        let account = users::get(&mut tx, user)
            .await?
            .ok_or_else(|| MicrosoftError::Internal("the account is gone".to_owned()))?;
        let admitted = if account.disabled {
            signed_in(&mut tx, &actor, origin, Outcome::Denied, "disabled", person).await?;
            Admitted::Disabled
        } else if users::locked_for_seconds(&mut tx, user).await?.is_some() {
            signed_in(&mut tx, &actor, origin, Outcome::Denied, "locked", person).await?;
            Admitted::Locked
        } else {
            users::record_sign_in(&mut tx, user).await?;
            signed_in(&mut tx, &actor, origin, Outcome::Success, "ok", person).await?;
            Admitted::Yes(account)
        };
        tx.commit().await?;
        Ok(admitted)
    }
}

/// Someone who is also in Active Directory comes in to that account, with
/// what the directory gives, whatever their groups at Microsoft are. `None`:
/// they are not.
async fn in_directory(
    tx: &mut PgConnection,
    person: &Person,
    origin: &Origin,
) -> Result<Option<Result<Admitted, MicrosoftError>>, MicrosoftError> {
    let by_sid = match &person.windows_sid {
        Some(sid) => directory::account(tx, directory::By::Sid(sid)).await?,
        None => None,
    };
    let known = match by_sid {
        Some(a) => Some(a),
        None => directory::account(tx, directory::By::Microsoft(&person.external_id)).await?,
    };
    let Some(known) = known else { return Ok(None) };
    let system = Actor::system("Microsoft");
    // An account from before both were known to be one person.
    let guid = uuid::Uuid::parse_str(&known.guid).map_err(|e| MicrosoftError::Internal(e.to_string()))?;
    if let (Some(old), Some(sid)) = (db::find_user(tx, &person.external_id).await?, &person.windows_sid) {
        db::set_sid(tx, old, Some(sid)).await?;
    }
    let id = match &person.windows_sid {
        Some(sid) => crate::directory::account_of(tx, guid, sid, &system, origin)
            .await?
            .unwrap_or(known.id),
        None => known.id,
    };
    directory::set_microsoft_id(tx, id, &person.external_id).await?;
    let account = users::get(tx, id)
        .await?
        .ok_or_else(|| MicrosoftError::Internal("the account is gone".to_owned()))?;
    let actor = Actor::user(id, &account.username);
    if known.out.is_some() || !known.fresh {
        let (reason, why) = if known.out.is_some() {
            (
                "directory_out",
                "Your Windows account has no access to Sentinel. Ask an administrator to add you.",
            )
        } else {
            (
                "directory_unavailable",
                "Active Directory has not answered for a day, so Sentinel cannot tell whether you \
                 may come in. Ask an administrator.",
            )
        };
        signed_in(tx, &actor, origin, Outcome::Denied, reason, person).await?;
        return Ok(Some(Err(MicrosoftError::NoAccess(why.to_owned()))));
    }
    if account.disabled {
        signed_in(tx, &actor, origin, Outcome::Denied, "disabled", person).await?;
        return Ok(Some(Ok(Admitted::Disabled)));
    }
    if users::locked_for_seconds(tx, id).await?.is_some() {
        signed_in(tx, &actor, origin, Outcome::Denied, "locked", person).await?;
        return Ok(Some(Ok(Admitted::Locked)));
    }
    users::record_sign_in(tx, id).await?;
    signed_in(tx, &actor, origin, Outcome::Success, "ok", person).await?;
    Ok(Some(Ok(Admitted::Yes(account))))
}

impl Person {
    fn is_in(&self, g: &Group) -> bool {
        g.object_id == self.object_id || self.groups.contains(&g.object_id)
    }
}

async fn signed_in(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    outcome: Outcome,
    reason: &str,
    person: &Person,
) -> Result<(), sentinel_store::StoreError> {
    let target = actor.id.map(|id| id.to_string());
    audit::audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action: "auth.microsoft",
            outcome,
            target: target.as_deref().map(|id| ("user", id)),
            detail: json!({ "reason": reason, "second_step": person.second_step }),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_microsoft_become_names_here() {
        assert_eq!(
            sentinel_name("Alex@example.org").as_deref(),
            Some("Alex@example.org")
        );
        assert_eq!(
            sentinel_name("pat_example.com#EXT#@example.org").as_deref(),
            Some("pat_example.com.EXT.@example.org")
        );
        assert_eq!(sentinel_name("+1 555").as_deref(), Some("1.555"));
        assert_eq!(sentinel_name("é"), None);
        assert_eq!(sentinel_name(&"a".repeat(99)).map(|n| n.len()), Some(64));
    }

    #[test]
    fn ids() {
        assert!(is_guid("3f0a7c1e-52b8-4d6f-9c3a-1b2c3d4e5f60"));
        for bad in [
            "",
            "common",
            "3f0a7c1e52b84d6f9c3a1b2c3d4e5f60",
            "{3f0a7c1e-52b8-4d6f-9c3a-1b2c3d4e5f60}",
        ] {
            assert!(!is_guid(bad), "{bad}");
        }
    }
}
