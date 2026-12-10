//! Managing roles, users' access and invitations (needs `users.manage`).
//!
//! **Nobody grants more than they have:** someone who is not an
//! administrator can only give roles whose permissions they hold
//! themselves (never Administrator), only within their own scope, and
//! cannot change an administrator's access. The last enabled
//! administrator cannot lose the role. Changing a user's access, or a role
//! they have, ends their sessions so it applies at once. Developer notes:
//! `v2/docs/dev/roles.md`; user-facing: `v2/help/users-and-roles.md`.

use std::collections::HashMap;

use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::folders;
use sentinel_store::links;
use sentinel_store::roles::{self, ADMIN, NAME_TAKEN, Role};
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::access::{Access, PERMISSIONS, Permission, Scope};
use crate::accounts::Accounts;
use crate::accounts::links::{LinkError, NewInvite};

/// Why a change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum RoleError {
    /// No such role, user or invitation.
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Another role has this name.
    #[error("Another role already has this name.")]
    NameTaken,
    /// Built-in roles are fixed.
    #[error("Built-in roles cannot be changed or deleted; make your own role instead.")]
    BuiltIn,
    /// The role is still given to someone.
    #[error("Someone still has this role (or an open invitation gives it); give them another role first.")]
    InUse,
    /// The last administrator would be lost.
    #[error("There must always be at least one enabled administrator.")]
    LastAdmin,
    /// The caller would grant more than they have.
    #[error("You can only give roles and sites that you have yourself.")]
    TooMuch,
    /// Sending the invitation failed.
    #[error(transparent)]
    Link(#[from] LinkError),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for RoleError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn invalid(field: &'static str, msg: &str) -> RoleError {
    RoleError::Invalid(field, msg.to_owned())
}

/// A role as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RoleView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Built in (cannot be changed or deleted).
    pub built_in: bool,
    /// Administrator: every permission, never limited to sites.
    pub admin: bool,
    /// Permission keys (every key for the Administrator).
    pub permissions: Vec<String>,
    /// How many accounts have it.
    pub users: i64,
}

impl From<&Role> for RoleView {
    fn from(r: &Role) -> Self {
        let admin = r.built_in.as_deref() == Some("admin");
        Self {
            id: r.id,
            name: r.name.clone(),
            description: r.description.clone(),
            built_in: r.built_in.is_some(),
            admin,
            permissions: if admin {
                PERMISSIONS.iter().map(|(_, i)| i.key.to_owned()).collect()
            } else {
                r.permissions.clone()
            },
            users: r.users,
        }
    }
}

/// A folder or site in a scope.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ScopeFolder {
    /// Folder id.
    pub id: i64,
    /// Its path, e.g. `HQ / Server room`.
    pub path: String,
}

/// An account as admins see it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UserAccessView {
    /// Id.
    pub id: i64,
    /// Sign-in name.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Email.
    pub email: Option<String>,
    /// `local`, `ad` or `entra`.
    pub source: String,
    /// Cannot sign in.
    pub disabled: bool,
    /// Role id.
    pub role_id: i64,
    /// Role name.
    pub role: String,
    /// Folders and sites the account is limited to; empty: all sites.
    pub scope: Vec<ScopeFolder>,
    /// Has a second step (authenticator app or passkey).
    pub mfa: bool,
    /// Last sign-in (RFC 3339, UTC).
    pub last_sign_in_at: Option<String>,
}

/// An open invitation.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct InvitationView {
    /// Id.
    pub id: i64,
    /// Sign-in name the account will get.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Where it was sent.
    pub email: String,
    /// Role id.
    pub role_id: i64,
    /// Role name.
    pub role: String,
    /// Scope.
    pub scope: Vec<ScopeFolder>,
    /// Who sent it.
    pub invited_by: Option<String>,
    /// When the link stops working (RFC 3339, UTC).
    pub expires_at: String,
}

/// A role as given by a person.
#[derive(Debug, Clone, Default)]
pub struct RoleInput {
    /// Name (1 to 64 characters).
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Permission keys.
    pub permissions: Vec<String>,
}

/// A role and scope to give someone.
#[derive(Debug, Clone, Default)]
pub struct AccessInput {
    /// Role id.
    pub role_id: i64,
    /// Folder or site ids; empty: everywhere.
    pub scope: Vec<i64>,
}

/// An invitation as given by a person.
#[derive(Debug, Clone, Default)]
pub struct InviteInput {
    /// Sign-in name.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Where to send it.
    pub email: String,
    /// Role and scope the account gets.
    pub access: AccessInput,
}

fn check_role(input: &RoleInput) -> Result<(String, String, Vec<String>), RoleError> {
    let name = input.name.trim().to_owned();
    let n = name.chars().count();
    if n == 0 || n > 64 || name.chars().any(char::is_control) {
        return Err(invalid("name", "Use 1 to 64 characters for the name."));
    }
    let description = input.description.trim().to_owned();
    if description.chars().count() > 500 {
        return Err(invalid(
            "description",
            "Use at most 500 characters for the description.",
        ));
    }
    let mut permissions = Vec::new();
    for key in &input.permissions {
        let p = Permission::from_key(key.trim()).ok_or_else(|| {
            RoleError::Invalid("permissions", format!("There is no permission named {key}."))
        })?;
        if !permissions.contains(&p.key().to_owned()) {
            permissions.push(p.key().to_owned());
        }
    }
    Ok((name, description, permissions))
}

/// Paths of every folder, for showing scopes.
async fn folder_paths(conn: &mut sqlx::PgConnection) -> Result<HashMap<i64, String>, RoleError> {
    let all = folders::list(conn).await?;
    Ok(crate::folders::views(&all)
        .into_iter()
        .map(|v| {
            let path = if v.path.is_empty() {
                v.name.clone()
            } else {
                v.path.join(" / ")
            };
            (v.id, path)
        })
        .collect())
}

fn scope_view(ids: &[i64], paths: &HashMap<i64, String>) -> Vec<ScopeFolder> {
    ids.iter()
        .map(|id| ScopeFolder {
            id: *id,
            path: paths.get(id).cloned().unwrap_or_default(),
        })
        .collect()
}

/// The roles, users and invitations service.
#[derive(Debug, Clone)]
pub struct Roles {
    store: Store,
}

impl Roles {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every role.
    pub async fn list(&self) -> Result<Vec<RoleView>, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(roles::list(&mut conn).await?.iter().map(RoleView::from).collect())
    }

    /// Refuses a role with permissions the caller lacks.
    fn within(caller: &Access, permissions: &[String]) -> Result<(), RoleError> {
        if caller.admin
            || permissions
                .iter()
                .all(|k| Permission::from_key(k).is_some_and(|p| caller.can(p)))
        {
            Ok(())
        } else {
            Err(RoleError::TooMuch)
        }
    }

    /// Creates a custom role.
    pub async fn create(
        &self,
        caller: &Access,
        input: &RoleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RoleView, RoleError> {
        let (name, description, permissions) = check_role(input)?;
        Self::within(caller, &permissions)?;
        let mut tx = self.store.pool().begin().await?;
        let id = roles::insert(&mut tx, &name, &description, &permissions)
            .await
            .map_err(name_taken)?;
        let after = role_view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            "role",
            id,
            ChangeAction::Create,
            None,
            Some(json!(after)),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Changes a custom role; everyone who has it is signed out so the
    /// change applies at once.
    pub async fn update(
        &self,
        caller: &Access,
        id: i64,
        input: &RoleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RoleView, RoleError> {
        let (name, description, permissions) = check_role(input)?;
        let mut tx = self.store.pool().begin().await?;
        let before = role_view(&mut tx, id).await?;
        if before.built_in {
            return Err(RoleError::BuiltIn);
        }
        // Taking permissions away is a grant too: both old and new must
        // be within the caller's.
        Self::within(caller, &before.permissions)?;
        Self::within(caller, &permissions)?;
        roles::update(&mut tx, id, &name, &description, &permissions)
            .await
            .map_err(name_taken)?;
        let after = role_view(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            "role",
            id,
            ChangeAction::Update,
            Some(json!(before)),
            Some(json!(after)),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Deletes a custom role nobody has.
    pub async fn delete(
        &self,
        caller: &Access,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RoleError> {
        let mut tx = self.store.pool().begin().await?;
        let before = role_view(&mut tx, id).await?;
        if before.built_in {
            return Err(RoleError::BuiltIn);
        }
        Self::within(caller, &before.permissions)?;
        if !roles::delete(&mut tx, id).await? {
            return Err(RoleError::InUse);
        }
        record(
            &mut tx,
            actor,
            origin,
            "role",
            id,
            ChangeAction::Delete,
            Some(json!(before)),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Every account with its role and scope.
    pub async fn users(&self) -> Result<Vec<UserAccessView>, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        let names: HashMap<i64, String> = roles::list(&mut conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect();
        let paths = folder_paths(&mut conn).await?;
        Ok(roles::users(&mut conn)
            .await?
            .into_iter()
            .map(|u| UserAccessView {
                id: u.id,
                username: u.username,
                display_name: u.display_name,
                email: u.email,
                source: u.source,
                disabled: u.disabled,
                role: names.get(&u.role_id).cloned().unwrap_or_default(),
                role_id: u.role_id,
                scope: scope_view(&u.scope, &paths),
                mfa: u.mfa,
                last_sign_in_at: u.last_sign_in_at,
            })
            .collect())
    }

    /// Checks a role and scope the caller wants to give. Returns the
    /// scope, deduplicated.
    async fn check_grant(
        conn: &mut sqlx::PgConnection,
        caller: &Access,
        input: &AccessInput,
    ) -> Result<Vec<i64>, RoleError> {
        let role = roles::get(conn, input.role_id)
            .await?
            .ok_or_else(|| invalid("role_id", "That role was not found."))?;
        let mut scope = input.scope.clone();
        scope.sort_unstable();
        scope.dedup();
        if role.id == ADMIN && !scope.is_empty() {
            return Err(invalid(
                "scope",
                "Administrators see everything; choose another role to limit someone to sites.",
            ));
        }
        if roles::existing_folders(conn, &scope).await? != i64::try_from(scope.len()).unwrap_or(i64::MAX) {
            return Err(invalid("scope", "A folder in the scope was not found."));
        }
        if !caller.admin {
            if role.id == ADMIN {
                return Err(RoleError::TooMuch);
            }
            Self::within(caller, &role.permissions)?;
            // A scoped caller gives only scopes inside their own; an
            // empty scope (everywhere) only if they have it.
            let inside = match &caller.scope {
                Scope::All => true,
                Scope::Folders { .. } => {
                    !scope.is_empty() && scope.iter().all(|f| caller.scope.sees_folder(*f))
                }
            };
            if !inside {
                return Err(RoleError::TooMuch);
            }
        }
        Ok(scope)
    }

    /// Gives a user a role and scope. Their sessions end so the change
    /// applies at once.
    pub async fn set_access(
        &self,
        caller: &Access,
        user_id: i64,
        input: &AccessInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<UserAccessView, RoleError> {
        let mut tx = self.store.pool().begin().await?;
        roles::lock_admins(&mut tx).await?;
        let before = roles::user_access(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        if !caller.admin && before.role_id == ADMIN {
            return Err(RoleError::TooMuch);
        }
        if !caller.admin {
            // The current access must be one the caller could give, or
            // they could take access from someone above them.
            Self::check_grant(
                &mut tx,
                caller,
                &AccessInput {
                    role_id: before.role_id,
                    scope: before.scope.clone(),
                },
            )
            .await?;
        }
        let scope = Self::check_grant(&mut tx, caller, input).await?;
        if before.role_id == ADMIN
            && input.role_id != ADMIN
            && roles::other_admins(&mut tx, user_id).await? == 0
        {
            return Err(RoleError::LastAdmin);
        }
        roles::set_user_access(&mut tx, user_id, input.role_id, &scope).await?;
        let after = roles::user_access(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        let as_json =
            |a: &roles::UserAccess| json!({ "role_id": a.role_id, "role": a.role_name, "scope": a.scope });
        record(
            &mut tx,
            actor,
            origin,
            "user_access",
            user_id,
            ChangeAction::Update,
            Some(as_json(&before)),
            Some(as_json(&after)),
        )
        .await?;
        tx.commit().await?;
        self.users()
            .await?
            .into_iter()
            .find(|u| u.id == user_id)
            .ok_or(RoleError::NotFound("The user"))
    }

    /// Open invitations.
    pub async fn invitations(&self) -> Result<Vec<InvitationView>, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        let names: HashMap<i64, String> = roles::list(&mut conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect();
        let paths = folder_paths(&mut conn).await?;
        Ok(links::open_invitations(&mut conn)
            .await?
            .into_iter()
            .map(|i| InvitationView {
                id: i.id,
                username: i.username,
                display_name: i.display_name,
                email: i.email,
                role: names.get(&i.role_id).cloned().unwrap_or_default(),
                role_id: i.role_id,
                scope: scope_view(&i.scope_folder_ids, &paths),
                invited_by: i.invited_by,
                expires_at: i.expires_at,
            })
            .collect())
    }

    /// Invites someone with a role and scope (email with a one-use link).
    pub async fn invite(
        &self,
        accounts: &Accounts,
        caller: &Access,
        input: &InviteInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, RoleError> {
        let scope = {
            let mut conn = self.store.pool().acquire().await?;
            Self::check_grant(&mut conn, caller, &input.access).await?
        };
        Ok(accounts
            .invite(
                &NewInvite {
                    username: &input.username,
                    display_name: &input.display_name,
                    email: &input.email,
                    role_id: input.access.role_id,
                    scope_folder_ids: &scope,
                },
                actor,
                origin,
            )
            .await?)
    }

    /// Revokes an open invitation, if the caller could have sent it.
    /// Returns false if there was none.
    pub async fn revoke(
        &self,
        accounts: &Accounts,
        caller: &Access,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        let Some(inv) = links::open_invitations(&mut conn)
            .await?
            .into_iter()
            .find(|i| i.id == id)
        else {
            return Ok(false);
        };
        if !caller.admin {
            Self::check_grant(
                &mut conn,
                caller,
                &AccessInput {
                    role_id: inv.role_id,
                    scope: inv.scope_folder_ids,
                },
            )
            .await?;
        }
        drop(conn);
        Ok(accounts.revoke_invitation(id, actor, origin).await?)
    }
}

async fn role_view(conn: &mut sqlx::PgConnection, id: i64) -> Result<RoleView, RoleError> {
    roles::get(conn, id)
        .await?
        .map(|r| RoleView::from(&r))
        .ok_or(RoleError::NotFound("The role"))
}

fn name_taken(e: StoreError) -> RoleError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        RoleError::NameTaken
    } else {
        e.into()
    }
}

#[allow(clippy::too_many_arguments)]
async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    object_type: &str,
    id: i64,
    action: ChangeAction,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), RoleError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type,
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

    #[test]
    fn role_input_is_checked() {
        let input = |name: &str, perms: &[&str]| RoleInput {
            name: name.to_owned(),
            description: String::new(),
            permissions: perms.iter().map(|p| (*p).to_owned()).collect(),
        };
        let ok = check_role(&input(
            " Network operator ",
            &["inventory.edit", "inventory.edit", "problems.act"],
        ));
        assert_eq!(
            ok.ok(),
            Some((
                "Network operator".to_owned(),
                String::new(),
                vec!["inventory.edit".to_owned(), "problems.act".to_owned()]
            ))
        );
        assert!(check_role(&input("", &[])).is_err());
        assert!(check_role(&input("x", &["root"])).is_err());
    }
}
