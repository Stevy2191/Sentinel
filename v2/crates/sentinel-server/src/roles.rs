//! Managing roles, users' access and invitations (needs `users.manage`).
//!
//! A role is a list of grants (permissions, everywhere or on host groups);
//! a person can have several roles (B9).
//!
//! **Nobody grants more than they have:** someone who is not an
//! administrator can only give roles whose grants they hold themselves
//! (each permission everywhere, or on at least the same host groups; never
//! Administrator), only within their own scope, and cannot change an
//! administrator's access. The last enabled
//! administrator cannot lose the role. Changing a user's access, or a role
//! they have, ends their sessions so it applies at once. Developer notes:
//! `v2/docs/dev/roles.md`; user-facing: `v2/help/users-and-roles.md`.

use std::collections::{BTreeSet, HashMap};

use secrecy::SecretString;
use sentinel_store::audit::{self, Actor, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::first_run;
use sentinel_store::folders;
use sentinel_store::links;
use sentinel_store::mfa;
use sentinel_store::roles::{self, ADMIN, Grant, NAME_TAKEN, Role};
use sentinel_store::users;
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::access::{Access, GrantView, PERMISSIONS, Permission, Reach, RoleRef, Scope};
use crate::accounts::links::{LinkError, NewInvite};
use crate::accounts::preferences::{NOT_A_PAGE, is_page};
use crate::accounts::{AccountError, Accounts, NewAccount};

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
    /// Built-in roles are fixed, but for their start page.
    #[error(
        "Built-in roles cannot be deleted, and only their start page can be changed; make your own role instead."
    )]
    BuiltIn,
    /// The role is still given to someone.
    #[error("Someone still has this role (or an open invitation gives it); give them another role first.")]
    InUse,
    /// The last administrator would be lost.
    #[error("There must always be at least one enabled administrator with a local account.")]
    LastAdmin,
    /// The caller would grant more than they have.
    #[error("You can only give roles and sites that you have yourself.")]
    TooMuch,
    /// People change their own account on their profile, which asks for
    /// their current password.
    #[error("Change your own account on your profile page.")]
    Yourself,
    /// Only accounts that are turned off can be deleted.
    #[error("Turn the account off before you delete it.")]
    StillOn,
    /// Changing the account failed.
    #[error(transparent)]
    Account(#[from] AccountError),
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
    /// Built in (only its start page can be changed).
    pub built_in: bool,
    /// Administrator: every permission, never limited to sites.
    pub admin: bool,
    /// What it allows where, in order (one grant of every permission,
    /// everywhere, for the Administrator).
    pub grants: Vec<GrantView>,
    /// Every permission key in its grants, for lists.
    pub permissions: Vec<String>,
    /// How many accounts have it.
    pub users: i64,
    /// The page to open after signing in, for people who picked none
    /// themselves; null is the Overview.
    pub start_page: Option<String>,
}

impl From<&Role> for RoleView {
    fn from(r: &Role) -> Self {
        let admin = r.built_in.as_deref() == Some("admin");
        let grants: Vec<GrantView> = if admin {
            vec![GrantView {
                permissions: PERMISSIONS.iter().map(|(_, i)| i.key.to_owned()).collect(),
                everywhere: true,
                host_groups: Vec::new(),
            }]
        } else {
            r.grants
                .iter()
                .map(|g| GrantView {
                    permissions: g.permissions.clone(),
                    everywhere: g.everywhere,
                    host_groups: g.host_groups.clone(),
                })
                .collect()
        };
        let held: BTreeSet<&str> = grants
            .iter()
            .flat_map(|g| g.permissions.iter().map(String::as_str))
            .collect();
        Self {
            id: r.id,
            name: r.name.clone(),
            description: r.description.clone(),
            built_in: r.built_in.is_some(),
            admin,
            permissions: PERMISSIONS
                .iter()
                .filter(|(_, i)| held.contains(i.key))
                .map(|(_, i)| i.key.to_owned())
                .collect(),
            grants,
            users: r.users,
            start_page: r.start_page.clone(),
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
    /// Locked for now after too many failed sign-ins.
    pub locked: bool,
    /// Roles.
    pub roles: Vec<RoleRef>,
    /// Folders and sites the account is limited to; empty: all sites.
    pub scope: Vec<ScopeFolder>,
    /// Has a second step (authenticator app or passkey).
    pub mfa: bool,
    /// Needs one after the password (local accounts).
    pub second_step_required: bool,
    /// Last sign-in (RFC 3339, UTC).
    pub last_sign_in_at: Option<String>,
    /// Why Active Directory keeps them out: `disabled`, `expired`, `gone` or
    /// `no_group`.
    pub directory_out: Option<String>,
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
    /// Roles the account will get.
    pub roles: Vec<RoleRef>,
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
    /// What it allows where.
    pub grants: Vec<GrantView>,
    /// The page to open after signing in.
    pub start_page: Option<String>,
}

/// Roles and a scope to give someone.
#[derive(Debug, Clone, Default)]
pub struct AccessInput {
    /// Role ids (at least one).
    pub role_ids: Vec<i64>,
    /// Folder or site ids; empty: everywhere.
    pub scope: Vec<i64>,
}

/// A new local account as given by a person.
#[derive(Debug)]
pub struct NewUserInput {
    /// Sign-in name.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Email, if any.
    pub email: Option<String>,
    /// The first password.
    pub password: SecretString,
    /// Roles and scope.
    pub access: AccessInput,
}

/// An account's details as given by a person.
#[derive(Debug, Clone, Default)]
pub struct UserInput {
    /// Name shown.
    pub display_name: String,
    /// Email, if any.
    pub email: Option<String>,
    /// Cannot sign in.
    pub disabled: bool,
    /// Needs a second step after the password; `None`: not changed.
    pub second_step_required: Option<bool>,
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
    /// Roles and scope the account gets.
    pub access: AccessInput,
}

/// Most grants in one role.
pub const MAX_GRANTS: usize = 20;

/// Checks a role's name, description and grants (host groups are checked
/// against the database by [`check_groups_exist`]).
fn check_role(input: &RoleInput) -> Result<(String, String, Vec<Grant>), RoleError> {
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
    if input.grants.len() > MAX_GRANTS {
        return Err(invalid("grants", "A role can have at most 20 grants."));
    }
    let mut grants = Vec::new();
    for g in &input.grants {
        let mut perms: BTreeSet<Permission> = BTreeSet::new();
        for key in &g.permissions {
            let p = Permission::from_key(key.trim()).ok_or_else(|| {
                RoleError::Invalid("grants", format!("There is no permission named {key}."))
            })?;
            if !g.everywhere && !p.on_hosts() {
                return Err(RoleError::Invalid(
                    "grants",
                    format!(
                        "\"{}\" can only be given everywhere, not on host groups.",
                        p.key()
                    ),
                ));
            }
            perms.insert(p);
        }
        if perms.is_empty() {
            return Err(invalid("grants", "Each grant needs at least one permission."));
        }
        let host_groups: Vec<i64> = if g.everywhere {
            Vec::new()
        } else {
            let ids: BTreeSet<i64> = g.host_groups.iter().copied().collect();
            if ids.is_empty() {
                return Err(invalid(
                    "grants",
                    "Pick at least one host group, or give the permissions everywhere.",
                ));
            }
            ids.into_iter().collect()
        };
        grants.push(Grant {
            permissions: perms.iter().map(|p| p.key().to_owned()).collect(),
            everywhere: g.everywhere,
            host_groups,
        });
    }
    Ok((name, description, grants))
}

fn check_start_page(input: &RoleInput) -> Result<Option<&str>, RoleError> {
    match input.start_page.as_deref() {
        Some(page) if !is_page(page) => Err(invalid("start_page", NOT_A_PAGE)),
        page => Ok(page),
    }
}

async fn check_groups_exist(conn: &mut sqlx::PgConnection, grants: &[Grant]) -> Result<(), RoleError> {
    let known: BTreeSet<i64> = sentinel_store::host_groups::list(conn)
        .await?
        .into_iter()
        .map(|g| g.id)
        .collect();
    if grants
        .iter()
        .flat_map(|g| g.host_groups.iter())
        .all(|id| known.contains(id))
    {
        Ok(())
    } else {
        Err(invalid("grants", "A host group in the grants was not found."))
    }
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

    /// Refuses grants the caller does not hold: each permission must be
    /// theirs everywhere, or, for a grant on host groups, on at least
    /// those groups.
    fn within(caller: &Access, grants: &[Grant]) -> Result<(), RoleError> {
        if caller.admin {
            return Ok(());
        }
        for g in grants {
            for key in &g.permissions {
                let Some(p) = Permission::from_key(key) else {
                    continue;
                };
                let ok = match caller.reach(p) {
                    Reach::Everywhere => true,
                    Reach::Groups(mine) => !g.everywhere && g.host_groups.iter().all(|id| mine.contains(id)),
                };
                if !ok {
                    return Err(RoleError::TooMuch);
                }
            }
        }
        Ok(())
    }

    /// Creates a custom role.
    pub async fn create(
        &self,
        caller: &Access,
        input: &RoleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RoleView, RoleError> {
        let (name, description, grants) = check_role(input)?;
        let start_page = check_start_page(input)?;
        Self::within(caller, &grants)?;
        let mut tx = self.store.pool().begin().await?;
        check_groups_exist(&mut tx, &grants).await?;
        let id = roles::insert(&mut tx, &name, &description, &grants)
            .await
            .map_err(name_taken)?;
        if start_page.is_some() {
            roles::set_start_page(&mut tx, id, start_page).await?;
        }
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

    /// Changes a role; everyone who has it is signed out so the change
    /// applies at once, unless only the start page changes. That is all
    /// that can change on a built-in role.
    pub async fn update(
        &self,
        caller: &Access,
        id: i64,
        input: &RoleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RoleView, RoleError> {
        let (name, description, grants) = check_role(input)?;
        let start_page = check_start_page(input)?;
        let mut tx = self.store.pool().begin().await?;
        let old = roles::get(&mut tx, id)
            .await?
            .ok_or(RoleError::NotFound("The role"))?;
        let before = RoleView::from(&old);
        let same = check_role(&RoleInput {
            name: before.name.clone(),
            description: before.description.clone(),
            grants: before.grants.clone(),
            start_page: None,
        })
        .is_ok_and(|old| old == (name.clone(), description.clone(), grants.clone()));
        if before.built_in && !same {
            return Err(RoleError::BuiltIn);
        }
        // The Administrator's permissions are not in its stored grants.
        if before.admin && !caller.admin {
            return Err(RoleError::TooMuch);
        }
        // Taking permissions away is a grant too: both old and new must
        // be within the caller's.
        Self::within(caller, &old.grants)?;
        Self::within(caller, &grants)?;
        if !same {
            check_groups_exist(&mut tx, &grants).await?;
            roles::update(&mut tx, id, &name, &description, &grants)
                .await
                .map_err(name_taken)?;
        }
        roles::set_start_page(&mut tx, id, start_page).await?;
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
        let old = roles::get(&mut tx, id)
            .await?
            .ok_or(RoleError::NotFound("The role"))?;
        let before = RoleView::from(&old);
        if before.built_in {
            return Err(RoleError::BuiltIn);
        }
        Self::within(caller, &old.grants)?;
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
        let names = role_names(&mut conn).await?;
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
                locked: u.locked,
                roles: role_refs(&u.roles, &names),
                scope: scope_view(&u.scope, &paths),
                mfa: u.mfa,
                second_step_required: u.second_step_required,
                last_sign_in_at: u.last_sign_in_at,
                directory_out: u.directory_out,
            })
            .collect())
    }

    /// Checks that roles and a scope exist and go together. Returns the
    /// role ids and the scope, sorted and deduplicated.
    pub(crate) async fn check_exists(
        conn: &mut sqlx::PgConnection,
        input: &AccessInput,
    ) -> Result<(Vec<i64>, Vec<i64>), RoleError> {
        let mut ids = input.role_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Err(invalid("role_ids", "Give at least one role."));
        }
        if ids.len() > 20 {
            return Err(invalid("role_ids", "Give at most 20 roles."));
        }
        let all = roles::list(conn).await?;
        if all.iter().filter(|r| ids.contains(&r.id)).count() != ids.len() {
            return Err(invalid("role_ids", "A role was not found."));
        }
        let mut scope = input.scope.clone();
        scope.sort_unstable();
        scope.dedup();
        if ids.contains(&ADMIN) && !scope.is_empty() {
            return Err(invalid(
                "scope",
                "Administrators see everything; leave out the Administrator role to limit someone to sites.",
            ));
        }
        if roles::existing_folders(conn, &scope).await? != i64::try_from(scope.len()).unwrap_or(i64::MAX) {
            return Err(invalid("scope", "A folder in the scope was not found."));
        }
        Ok((ids, scope))
    }

    /// Checks roles and a scope the caller wants to give. Returns the
    /// role ids and the scope, sorted and deduplicated.
    async fn check_grant(
        conn: &mut sqlx::PgConnection,
        caller: &Access,
        input: &AccessInput,
    ) -> Result<(Vec<i64>, Vec<i64>), RoleError> {
        let (ids, scope) = Self::check_exists(conn, input).await?;
        if !caller.admin {
            if ids.contains(&ADMIN) {
                return Err(RoleError::TooMuch);
            }
            for r in roles::list(conn).await?.iter().filter(|r| ids.contains(&r.id)) {
                Self::within(caller, &r.grants)?;
            }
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
        Ok((ids, scope))
    }

    /// Gives a user roles and a scope. Their sessions end so the change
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
        let before = Self::check_may_change(&mut tx, caller, user_id).await?;
        let (ids, scope) = Self::check_grant(&mut tx, caller, input).await?;
        if users::get(&mut tx, user_id)
            .await?
            .is_some_and(|u| u.source != "local")
        {
            return Err(invalid(
                "role_ids",
                "This person's roles and sites come from their groups. Change those in \
                 Admin > Authentication.",
            ));
        }
        if before.admin() && !ids.contains(&ADMIN) && roles::other_admins(&mut tx, user_id).await? == 0 {
            return Err(RoleError::LastAdmin);
        }
        roles::set_user_access(&mut tx, user_id, &ids, &scope).await?;
        let after = roles::user_access(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        record(
            &mut tx,
            actor,
            origin,
            "user_access",
            user_id,
            ChangeAction::Update,
            Some(access_json(&before)),
            Some(access_json(&after)),
        )
        .await?;
        tx.commit().await?;
        self.user(user_id).await
    }

    async fn user(&self, id: i64) -> Result<UserAccessView, RoleError> {
        self.users()
            .await?
            .into_iter()
            .find(|u| u.id == id)
            .ok_or(RoleError::NotFound("The user"))
    }

    /// Refuses unless the caller could have given this user the access they
    /// have now; otherwise they could act on (or sign in as) someone above
    /// them. Returns that access.
    async fn check_may_change(
        conn: &mut sqlx::PgConnection,
        caller: &Access,
        user_id: i64,
    ) -> Result<roles::UserAccess, RoleError> {
        let now = roles::user_access(conn, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        if !caller.admin {
            if now.admin() {
                return Err(RoleError::TooMuch);
            }
            let input = AccessInput {
                role_ids: now.role_ids(),
                scope: now.scope.clone(),
            };
            Self::check_grant(conn, caller, &input).await?;
        }
        Ok(now)
    }

    /// Refuses unless the caller could have given this user the access they
    /// have now. For what is kept elsewhere but acts for a person, such as
    /// where their alerts go.
    pub async fn may_change(&self, caller: &Access, user_id: i64) -> Result<(), RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::check_may_change(&mut conn, caller, user_id).await.map(drop)
    }

    /// Makes a local account with a first password, which its owner must
    /// change at the first sign-in.
    pub async fn create_user(
        &self,
        accounts: &Accounts,
        caller: &Access,
        input: &NewUserInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<UserAccessView, RoleError> {
        let (ids, scope) = {
            let mut conn = self.store.pool().acquire().await?;
            Self::check_grant(&mut conn, caller, &input.access).await?
        };
        let (user, _) = accounts
            .create_with_access(
                &NewAccount {
                    username: &input.username,
                    display_name: &input.display_name,
                    email: input.email.as_deref(),
                    password: &input.password,
                    must_change_password: true,
                },
                Some((&ids, &scope)),
                actor,
                origin,
            )
            .await?;
        self.user(user.id).await
    }

    /// Changes a user's name, email and whether they may sign in.
    pub async fn update_user(
        &self,
        caller: &Access,
        user_id: i64,
        input: &UserInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<UserAccessView, RoleError> {
        let display_name = input.display_name.trim();
        if display_name.chars().count() > 128 {
            return Err(AccountError::InvalidDisplayName.into());
        }
        let email = input.email.as_deref().map(str::trim).filter(|e| !e.is_empty());
        if email.is_some_and(|e| !crate::accounts::valid_email(e)) {
            return Err(AccountError::InvalidEmail.into());
        }
        let mut tx = self.store.pool().begin().await?;
        roles::lock_admins(&mut tx).await?;
        let access = Self::check_may_change(&mut tx, caller, user_id).await?;
        users::lock(&mut tx, user_id).await?;
        let before = users::get(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        // A directory's name and email come from the directory.
        if before.source != "local"
            && (before.display_name != display_name || before.email.as_deref() != email)
        {
            return Err(AccountError::NotLocal.into());
        }
        if input.disabled && !before.disabled {
            if actor.id == Some(user_id) {
                return Err(RoleError::Yourself);
            }
            if access.admin() && roles::other_admins(&mut tx, user_id).await? == 0 {
                return Err(RoleError::LastAdmin);
            }
        }
        users::update_account(&mut tx, user_id, display_name, email, input.disabled)
            .await
            .map_err(|e| match e.unique_violation() {
                Some(users::EMAIL_TAKEN) => AccountError::EmailTaken.into(),
                _ => RoleError::Store(e),
            })?;
        if let Some(required) = input
            .second_step_required
            .filter(|r| *r != before.second_step_required)
        {
            // Theirs is up to Microsoft and the settings for it.
            if before.source != "local" {
                return Err(AccountError::NotLocal.into());
            }
            users::set_second_step_required(&mut tx, user_id, required).await?;
        }
        // Reset links went to the old address.
        if before.email.as_deref() != email {
            links::end_resets(&mut tx, user_id).await?;
        }
        let after = users::get(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        record(
            &mut tx,
            actor,
            origin,
            "user",
            user_id,
            ChangeAction::Update,
            Some(json!(before)),
            Some(json!(after)),
        )
        .await?;
        tx.commit().await?;
        self.user(user_id).await
    }

    /// Deletes an account that is turned off, with its password, passkeys,
    /// API tokens, roles and sites. Its username and email are free again.
    /// The history keeps what it did, under its name.
    pub async fn delete_user(
        &self,
        caller: &Access,
        user_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RoleError> {
        let mut tx = self.store.pool().begin().await?;
        let access = Self::check_may_change(&mut tx, caller, user_id).await?;
        users::lock(&mut tx, user_id).await?;
        let user = users::get(&mut tx, user_id)
            .await?
            .ok_or(RoleError::NotFound("The user"))?;
        // Turning it off already refused oneself and the last administrator.
        if !user.disabled {
            return Err(RoleError::StillOn);
        }
        let mut before = json!(user);
        before["roles"] = json!(
            access
                .roles
                .iter()
                .map(|r| json!({ "id": r.id, "name": r.name }))
                .collect::<Vec<_>>()
        );
        before["scope"] = json!(access.scope);
        // Only the first administrator can finish setup; without them it
        // would stay open for good.
        if first_run::get(&mut tx, true).await?.admin_user_id == Some(user_id) {
            first_run::complete(&mut tx).await?;
        }
        users::delete(&mut tx, user_id).await?;
        record(
            &mut tx,
            actor,
            origin,
            "user",
            user_id,
            ChangeAction::Delete,
            Some(before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Gives someone a new password, which they must change at the next
    /// sign-in. Signs them out and ends a lockout.
    pub async fn reset_password(
        &self,
        accounts: &Accounts,
        caller: &Access,
        user_id: i64,
        password: &SecretString,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RoleError> {
        if actor.id == Some(user_id) {
            return Err(RoleError::Yourself);
        }
        {
            let mut conn = self.store.pool().acquire().await?;
            Self::check_may_change(&mut conn, caller, user_id).await?;
        }
        accounts
            .set_password(user_id, password, true, actor, origin)
            .await?;
        Ok(())
    }

    /// Removes someone's authenticator app, passkeys and recovery codes, for
    /// when they lost them. Signs them out; the next sign-in sets up a new
    /// second step.
    pub async fn reset_second_step(
        &self,
        caller: &Access,
        user_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RoleError> {
        if actor.id == Some(user_id) {
            return Err(RoleError::Yourself);
        }
        let mut tx = self.store.pool().begin().await?;
        Self::check_may_change(&mut tx, caller, user_id).await?;
        users::lock(&mut tx, user_id).await?;
        mfa::remove_all(&mut tx, user_id).await?;
        users::sign_out_everywhere(&mut tx, user_id).await?;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "user.mfa_reset",
                outcome: Outcome::Success,
                target: Some(("user", &user_id.to_string())),
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Open invitations.
    pub async fn invitations(&self) -> Result<Vec<InvitationView>, RoleError> {
        let mut conn = self.store.pool().acquire().await?;
        let names = role_names(&mut conn).await?;
        let paths = folder_paths(&mut conn).await?;
        Ok(links::open_invitations(&mut conn)
            .await?
            .into_iter()
            .map(|i| InvitationView {
                id: i.id,
                username: i.username,
                display_name: i.display_name,
                email: i.email,
                roles: role_refs(&i.role_ids, &names),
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
        let (ids, scope) = {
            let mut conn = self.store.pool().acquire().await?;
            Self::check_grant(&mut conn, caller, &input.access).await?
        };
        Ok(accounts
            .invite(
                &NewInvite {
                    username: &input.username,
                    display_name: &input.display_name,
                    email: &input.email,
                    role_ids: &ids,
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
                    role_ids: inv.role_ids,
                    scope: inv.scope_folder_ids,
                },
            )
            .await?;
        }
        drop(conn);
        Ok(accounts.revoke_invitation(id, actor, origin).await?)
    }
}

async fn role_names(conn: &mut sqlx::PgConnection) -> Result<HashMap<i64, String>, RoleError> {
    Ok(roles::list(conn)
        .await?
        .into_iter()
        .map(|r| (r.id, r.name))
        .collect())
}

fn role_refs(ids: &[i64], names: &HashMap<i64, String>) -> Vec<RoleRef> {
    ids.iter()
        .map(|id| RoleRef {
            id: *id,
            name: names.get(id).cloned().unwrap_or_default(),
        })
        .collect()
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

/// Roles and scope for the history.
pub(crate) fn access_json(a: &roles::UserAccess) -> serde_json::Value {
    json!({
        "roles": a.roles.iter().map(|r| json!({ "id": r.id, "name": r.name })).collect::<Vec<_>>(),
        "scope": a.scope,
    })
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
        let grant = |perms: &[&str], everywhere: bool, groups: &[i64]| GrantView {
            permissions: perms.iter().map(|p| (*p).to_owned()).collect(),
            everywhere,
            host_groups: groups.to_vec(),
        };
        let input = |name: &str, grants: Vec<GrantView>| RoleInput {
            name: name.to_owned(),
            description: String::new(),
            grants,
            start_page: None,
        };
        let ok = check_role(&input(
            " Network admin ",
            vec![
                grant(
                    &["devices.configure", "inventory.edit", "inventory.edit"],
                    false,
                    &[7, 7],
                ),
                grant(&["problems.act"], true, &[9]),
            ],
        ));
        assert_eq!(
            ok.ok(),
            Some((
                "Network admin".to_owned(),
                String::new(),
                vec![
                    Grant {
                        permissions: vec!["inventory.edit".to_owned(), "devices.configure".to_owned()],
                        everywhere: false,
                        host_groups: vec![7],
                    },
                    Grant {
                        permissions: vec!["problems.act".to_owned()],
                        everywhere: true,
                        host_groups: Vec::new(),
                    },
                ]
            ))
        );
        assert!(check_role(&input("", vec![])).is_err());
        assert!(check_role(&input("x", vec![grant(&["root"], true, &[])])).is_err());
        assert!(check_role(&input("x", vec![grant(&[], true, &[])])).is_err());
        // Non-host permissions only everywhere; host groups need a group.
        assert!(check_role(&input("x", vec![grant(&["users.manage"], false, &[1])])).is_err());
        assert!(check_role(&input("x", vec![grant(&["servers.act"], false, &[])])).is_err());
    }
}
