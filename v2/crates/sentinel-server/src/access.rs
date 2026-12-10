//! Who may do what, and where.
//!
//! A **role** gives permissions (what); a **scope** limits a user to
//! folders and sites and everything below them (where). Everyone who is
//! signed in may look at what is in their scope; changing anything needs
//! a permission. Administrators have every permission and are never
//! scoped. Every read and write of scoped things (folders, hosts and,
//! later, services, problems, maps, flows, reports) goes through
//! [`Scope`]: things outside it are "not found", never "forbidden", so
//! their existence does not leak. Developer notes: `v2/docs/dev/roles.md`;
//! user-facing: `v2/help/users-and-roles.md`.

use std::collections::HashSet;

use sentinel_store::roles;
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use utoipa::ToSchema;

/// A permission a role can give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Add and change folders, sites and hosts, and their settings.
    InventoryEdit,
    /// Acknowledge, comment, downtime and check now (phase 2).
    ProblemsAct,
    /// Network tools such as ping and traceroute (phase 4).
    ToolsUse,
    /// Users, roles and invitations.
    UsersManage,
    /// Server settings and integrations.
    SettingsManage,
    /// Read the audit log.
    AuditView,
}

/// A permission's key and what it allows, for the roles page.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct PermissionInfo {
    /// Key stored on roles, e.g. `inventory.edit`.
    pub key: &'static str,
    /// Short name.
    pub name: &'static str,
    /// What it allows.
    pub description: &'static str,
}

/// Every permission. Keep in step with `v2/help/users-and-roles.md`.
pub const PERMISSIONS: &[(Permission, PermissionInfo)] = &[
    (
        Permission::InventoryEdit,
        PermissionInfo {
            key: "inventory.edit",
            name: "Edit inventory",
            description: "Add and change folders, sites and hosts, and their settings",
        },
    ),
    (
        Permission::ProblemsAct,
        PermissionInfo {
            key: "problems.act",
            name: "Work on problems",
            description: "Acknowledge, comment, schedule downtime and check now",
        },
    ),
    (
        Permission::ToolsUse,
        PermissionInfo {
            key: "tools.use",
            name: "Use tools",
            description: "Network tools such as ping and traceroute",
        },
    ),
    (
        Permission::UsersManage,
        PermissionInfo {
            key: "users.manage",
            name: "Manage users",
            description: "Invite people and set their roles and site scopes; edit roles",
        },
    ),
    (
        Permission::SettingsManage,
        PermissionInfo {
            key: "settings.manage",
            name: "Manage settings",
            description: "Server settings and integrations",
        },
    ),
    (
        Permission::AuditView,
        PermissionInfo {
            key: "audit.view",
            name: "Read the audit log",
            description: "See who changed what and when",
        },
    ),
];

impl Permission {
    /// Its key, e.g. `inventory.edit`.
    pub fn key(self) -> &'static str {
        PERMISSIONS
            .iter()
            .find(|(p, _)| *p == self)
            .map_or("", |(_, i)| i.key)
    }

    /// The permission with this key.
    pub fn from_key(key: &str) -> Option<Self> {
        PERMISSIONS.iter().find(|(_, i)| i.key == key).map(|(p, _)| *p)
    }
}

/// Where a user may look and act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere.
    All,
    /// These folders and everything below them.
    Folders {
        /// The folders chosen for the user.
        roots: Vec<i64>,
        /// Those and every folder below them.
        visible: HashSet<i64>,
    },
}

impl Scope {
    /// Whether things in this folder are in scope.
    pub fn sees_folder(&self, folder_id: i64) -> bool {
        match self {
            Self::All => true,
            Self::Folders { visible, .. } => visible.contains(&folder_id),
        }
    }

    /// Whether this folder is one chosen for the user (it can be changed
    /// but not moved or deleted by them, since its parent is outside the
    /// scope).
    pub fn is_root(&self, folder_id: i64) -> bool {
        match self {
            Self::All => false,
            Self::Folders { roots, .. } => roots.contains(&folder_id),
        }
    }

    /// Whether the user sees everything.
    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }
}

/// What an API token may do with its owner's access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TokenScope {
    /// Read what the owner can read; no changes at all.
    Read,
    /// What the owner can do, except managing users and settings and
    /// reading the audit log.
    Write,
    /// Everything the owner can do (actions that need a fresh second step
    /// still need a signed-in person).
    Admin,
}

impl TokenScope {
    /// The stored key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Admin => "admin",
        }
    }

    /// From the stored key.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Permissions a `write` token never has.
const ADMIN_ONLY: [Permission; 3] = [
    Permission::UsersManage,
    Permission::SettingsManage,
    Permission::AuditView,
];

/// A user's role, permissions and scope, loaded per request.
#[derive(Debug, Clone)]
pub struct Access {
    /// The user.
    pub user_id: i64,
    /// Their role.
    pub role_id: i64,
    /// The role's name.
    pub role_name: String,
    /// Administrators may do everything, everywhere.
    pub admin: bool,
    /// What they may do.
    pub permissions: HashSet<Permission>,
    /// Where.
    pub scope: Scope,
}

impl Access {
    /// Loads a user's access. Unknown permission keys are ignored.
    pub async fn load(store: &Store, user_id: i64) -> Result<Self, StoreError> {
        let mut conn = store.pool().acquire().await?;
        let a = roles::user_access(&mut conn, user_id)
            .await?
            .ok_or(StoreError::Query(sqlx::Error::RowNotFound))?;
        let admin = a.built_in.as_deref() == Some("admin");
        let permissions = if admin {
            PERMISSIONS.iter().map(|(p, _)| *p).collect()
        } else {
            a.permissions
                .iter()
                .filter_map(|k| Permission::from_key(k))
                .collect()
        };
        // Administrators are never scoped (a scope stored by mistake is
        // ignored rather than trusted).
        let scope = if admin || a.scope.is_empty() {
            Scope::All
        } else {
            let visible = roles::subtree_ids(&mut conn, &a.scope)
                .await?
                .into_iter()
                .collect();
            Scope::Folders {
                roots: a.scope,
                visible,
            }
        };
        Ok(Self {
            user_id,
            role_id: a.role_id,
            role_name: a.role_name,
            admin,
            permissions,
            scope,
        })
    }

    /// Whether the user has this permission.
    pub fn can(&self, p: Permission) -> bool {
        self.permissions.contains(&p)
    }

    /// Narrows the owner's access to what a token with this scope may do.
    /// Never widens it: the site scope stays the owner's.
    #[must_use]
    pub fn limit_to(mut self, scope: TokenScope) -> Self {
        match scope {
            TokenScope::Read => {
                self.admin = false;
                self.permissions.clear();
            }
            TokenScope::Write => {
                self.admin = false;
                self.permissions.retain(|p| !ADMIN_ONLY.contains(p));
            }
            TokenScope::Admin => {}
        }
        self
    }

    /// The permission keys, sorted.
    pub fn permission_keys(&self) -> Vec<&'static str> {
        PERMISSIONS
            .iter()
            .filter(|(p, _)| self.can(*p))
            .map(|(_, i)| i.key)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for (p, info) in PERMISSIONS {
            assert_eq!(Permission::from_key(info.key), Some(*p));
            assert_eq!(p.key(), info.key);
        }
        assert_eq!(Permission::from_key("everything"), None);
    }

    #[test]
    fn scopes_see_their_subtrees() {
        let s = Scope::Folders {
            roots: vec![2],
            visible: [2, 5, 6].into_iter().collect(),
        };
        assert!(s.sees_folder(5));
        assert!(!s.sees_folder(1));
        assert!(!s.sees_folder(3));
        assert!(s.is_root(2) && !s.is_root(5));
        assert!(Scope::All.sees_folder(1) && !Scope::All.is_root(1));
    }

    #[test]
    fn tokens_never_widen_access() {
        let admin = Access {
            user_id: 1,
            role_id: 1,
            role_name: "Administrator".to_owned(),
            admin: true,
            permissions: PERMISSIONS.iter().map(|(p, _)| *p).collect(),
            scope: Scope::All,
        };
        let read = admin.clone().limit_to(TokenScope::Read);
        assert!(!read.admin && read.permissions.is_empty());
        let write = admin.clone().limit_to(TokenScope::Write);
        assert!(!write.admin);
        assert!(write.can(Permission::InventoryEdit) && !write.can(Permission::UsersManage));
        assert!(
            admin
                .clone()
                .limit_to(TokenScope::Admin)
                .can(Permission::UsersManage)
        );

        let viewer = Access {
            admin: false,
            permissions: HashSet::new(),
            scope: Scope::Folders {
                roots: vec![2],
                visible: [2].into_iter().collect(),
            },
            ..admin
        };
        let a = viewer.limit_to(TokenScope::Admin);
        assert!(a.permissions.is_empty() && !a.scope.is_all());
        for s in [TokenScope::Read, TokenScope::Write, TokenScope::Admin] {
            assert_eq!(TokenScope::from_key(s.key()), Some(s));
        }
    }
}
