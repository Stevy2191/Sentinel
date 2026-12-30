//! Who may do what, and where.
//!
//! A person has one or more **roles**. A role is a list of **grants**:
//! some permissions, everywhere or only on the hosts of some host groups
//! (B9). A **scope** limits a user to folders and sites and everything
//! below them. Everyone who is signed in may look at what is in their
//! scope; changing anything needs a permission, and a host permission
//! must cover that host. Administrators have every permission everywhere
//! and are never scoped. Every read and write of scoped things (folders, hosts and,
//! later, services, problems, maps, flows, reports) goes through
//! [`Scope`]: things outside it are "not found", never "forbidden", so
//! their existence does not leak. Developer notes: `v2/docs/dev/roles.md`;
//! user-facing: `v2/help/users-and-roles.md`.

use std::collections::{BTreeSet, HashMap, HashSet};

use sentinel_store::roles;
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

/// A permission a role can give.
/// Variant order is the registry order ([`PERMISSIONS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    /// Add and change folders, sites and hosts, and their settings.
    InventoryEdit,
    /// Acknowledge, comment, downtime and check now (phase 2).
    ProblemsAct,
    /// Run network tools (ping, MTR, port checks and others).
    ToolsUse,
    /// Users, roles and invitations.
    UsersManage,
    /// Server settings and integrations.
    SettingsManage,
    /// SNMP communities and other sign-ins for devices.
    CredentialsManage,
    /// Read the audit log.
    AuditView,
    /// See passwords and keys in copies of device configurations (phase 4).
    ConfigsView,
    /// See who watches what on media servers (later plan, L10).
    MediaView,
    /// Change network devices: ports, VLANs, configuration (phase 8; also
    /// needs the write sign-in).
    DevicesConfigure,
    /// Act on servers through the agent: restart services, run scripts
    /// (phase 5).
    ServersAct,
    /// Have API tokens, for scripts that act as the person.
    ApiUse,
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
    /// It is about hosts, so a grant can limit it to host groups. Other
    /// permissions are only ever given everywhere.
    pub on_hosts: bool,
}

/// Every permission. Keep in step with `v2/help/users-and-roles.md`.
pub const PERMISSIONS: &[(Permission, PermissionInfo)] = &[
    (
        Permission::InventoryEdit,
        PermissionInfo {
            key: "inventory.edit",
            name: "Edit inventory",
            description: "Add and change hosts, their settings, tags and labels; everywhere: also folders, sites and host groups",
            on_hosts: true,
        },
    ),
    (
        Permission::ProblemsAct,
        PermissionInfo {
            key: "problems.act",
            name: "Work on problems",
            description: "Acknowledge, comment, schedule downtime and check now",
            on_hosts: true,
        },
    ),
    (
        Permission::ToolsUse,
        PermissionInfo {
            key: "tools.use",
            name: "Use tools",
            description: "Network tools such as ping and traceroute",
            on_hosts: true,
        },
    ),
    (
        Permission::UsersManage,
        PermissionInfo {
            key: "users.manage",
            name: "Manage users",
            description: "Invite people and set their roles and site scopes; edit roles",
            on_hosts: false,
        },
    ),
    (
        Permission::SettingsManage,
        PermissionInfo {
            key: "settings.manage",
            name: "Manage settings",
            description: "Server settings and integrations",
            on_hosts: false,
        },
    ),
    (
        Permission::CredentialsManage,
        PermissionInfo {
            key: "credentials.manage",
            name: "Manage credentials",
            description: "Add and change the sign-ins Sentinel uses on devices, and choose where they may be used",
            on_hosts: false,
        },
    ),
    (
        Permission::AuditView,
        PermissionInfo {
            key: "audit.view",
            name: "Read the audit log",
            description: "See who changed what and when",
            on_hosts: false,
        },
    ),
    (
        Permission::ConfigsView,
        PermissionInfo {
            key: "configs.view",
            name: "See secrets in configurations",
            description: "See the passwords and keys in the copies of device configurations; without it they are hidden",
            on_hosts: true,
        },
    ),
    (
        Permission::MediaView,
        PermissionInfo {
            key: "media.view",
            name: "See who watches what",
            description: "See who watches or watched what on media servers; without it only how many streams there are",
            on_hosts: true,
        },
    ),
    (
        Permission::DevicesConfigure,
        PermissionInfo {
            key: "devices.configure",
            name: "Change network devices",
            description: "Change ports, VLANs and configuration on network devices (from phase 8; also needs the write sign-in)",
            on_hosts: true,
        },
    ),
    (
        Permission::ServersAct,
        PermissionInfo {
            key: "servers.act",
            name: "Act on servers",
            description: "Restart services and run scripts on servers through the agent (from phase 5)",
            on_hosts: true,
        },
    ),
    (
        Permission::ApiUse,
        PermissionInfo {
            key: "api.use",
            name: "Use the API",
            description: "Make API tokens, so that scripts can do what the person may do",
            on_hosts: false,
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

    /// Whether grants can limit it to host groups.
    pub fn on_hosts(self) -> bool {
        PERMISSIONS
            .iter()
            .find(|(p, _)| *p == self)
            .is_some_and(|(_, i)| i.on_hosts)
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
    /// For an AI assistant: only `/mcp`, where changes wait for the owner's
    /// yes. The rest of the API refuses it, so that whoever finds it in the
    /// settings of the assistant cannot go around that.
    Assistant,
    /// Everything the owner can do (changing accounts, secrets and
    /// settings still needs a signed-in person).
    Admin,
}

impl TokenScope {
    /// The stored key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Assistant => "assistant",
            Self::Admin => "admin",
        }
    }

    /// From the stored key.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "assistant" => Some(Self::Assistant),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Permissions a `write` token never has.
const ADMIN_ONLY: [Permission; 5] = [
    Permission::ConfigsView,
    Permission::MediaView,
    Permission::UsersManage,
    Permission::SettingsManage,
    Permission::AuditView,
];

/// Permissions an AI assistant never has, whoever it works for.
const NOT_FOR_ASSISTANTS: [Permission; 4] = [
    Permission::ConfigsView,
    Permission::MediaView,
    Permission::UsersManage,
    Permission::CredentialsManage,
];

/// Where a grant applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Every host (and, for non-host permissions, everything).
    Everywhere,
    /// The hosts of these host groups.
    Groups(BTreeSet<i64>),
}

/// Some permissions, everywhere or on some host groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// What.
    pub permissions: BTreeSet<Permission>,
    /// Where.
    pub on: Target,
}

impl Grant {
    /// From a stored grant; unknown keys are dropped, and a host-group
    /// grant keeps only host permissions.
    pub fn from_stored(g: &roles::Grant) -> Self {
        let on = if g.everywhere {
            Target::Everywhere
        } else {
            Target::Groups(g.host_groups.iter().copied().collect())
        };
        let permissions = g
            .permissions
            .iter()
            .filter_map(|k| Permission::from_key(k))
            .filter(|p| on == Target::Everywhere || p.on_hosts())
            .collect();
        Self { permissions, on }
    }
}

/// Where someone may use a permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Everywhere.
    Everywhere,
    /// On the hosts of these host groups (empty: nowhere).
    Groups(BTreeSet<i64>),
}

/// A grant as the API shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize, ToSchema)]
pub struct GrantView {
    /// Permission keys.
    pub permissions: Vec<String>,
    /// Everywhere; else only on the hosts of `host_groups`.
    pub everywhere: bool,
    /// Host group ids (empty when everywhere).
    #[serde(default)]
    pub host_groups: Vec<i64>,
}

impl From<&Grant> for GrantView {
    fn from(g: &Grant) -> Self {
        Self {
            permissions: g.permissions.iter().map(|p| p.key().to_owned()).collect(),
            everywhere: g.on == Target::Everywhere,
            host_groups: match &g.on {
                Target::Everywhere => Vec::new(),
                Target::Groups(ids) => ids.iter().copied().collect(),
            },
        }
    }
}

/// A role a user has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RoleRef {
    /// Role id.
    pub id: i64,
    /// Role name.
    pub name: String,
}

/// A user's roles, grants and scope, loaded per request.
#[derive(Debug, Clone)]
pub struct Access {
    /// The user.
    pub user_id: i64,
    /// Their roles.
    pub roles: Vec<RoleRef>,
    /// Administrators may do everything, everywhere.
    pub admin: bool,
    /// What they may do and on which hosts (every role's grants).
    pub grants: Vec<Grant>,
    /// Where they may look.
    pub scope: Scope,
    /// The page their roles open after signing in, unless they picked one.
    pub start_page: Option<String>,
}

impl Access {
    /// Sentinel itself, for what people set up to happen without them.
    pub fn system() -> Self {
        Self {
            user_id: 0,
            roles: Vec::new(),
            admin: true,
            grants: vec![Grant {
                permissions: PERMISSIONS.iter().map(|(p, _)| *p).collect(),
                on: Target::Everywhere,
            }],
            scope: Scope::All,
            start_page: None,
        }
    }

    /// Loads a user's access. Unknown permission keys are ignored.
    pub async fn load(store: &Store, user_id: i64) -> Result<Self, StoreError> {
        let mut conn = store.pool().acquire().await?;
        Self::read(&mut conn, user_id).await
    }

    /// The same on a connection.
    pub async fn read(conn: &mut PgConnection, user_id: i64) -> Result<Self, StoreError> {
        let a = roles::user_access(conn, user_id)
            .await?
            .ok_or(StoreError::Query(sqlx::Error::RowNotFound))?;
        let admin = a.admin();
        let grants = if admin {
            vec![Grant {
                permissions: PERMISSIONS.iter().map(|(p, _)| *p).collect(),
                on: Target::Everywhere,
            }]
        } else {
            a.roles
                .iter()
                .flat_map(|r| r.grants.iter().map(Grant::from_stored))
                .filter(|g| !g.permissions.is_empty())
                .collect()
        };
        let start_page = a.start_page().map(str::to_owned);
        // Administrators are never scoped (a scope stored by mistake is
        // ignored rather than trusted).
        let scope = if admin || a.scope.is_empty() {
            Scope::All
        } else {
            let visible = roles::subtree_ids(conn, &a.scope).await?.into_iter().collect();
            Scope::Folders {
                roots: a.scope,
                visible,
            }
        };
        Ok(Self {
            user_id,
            roles: a
                .roles
                .iter()
                .map(|r| RoleRef {
                    id: r.id,
                    name: r.name.clone(),
                })
                .collect(),
            admin,
            grants,
            scope,
            start_page,
        })
    }

    /// Whether the user has this permission anywhere (on some hosts at
    /// least). Host actions must also check the host: [`Access::reach`].
    pub fn can(&self, p: Permission) -> bool {
        self.grants.iter().any(|g| g.permissions.contains(&p))
    }

    /// Whether the user may have API tokens. Ask before
    /// [`Access::limit_to`]: it is about the owner, not about what one
    /// token may do.
    pub fn may_have_tokens(&self) -> bool {
        self.can(Permission::ApiUse)
    }

    /// Whether the user has this permission everywhere.
    pub fn can_everywhere(&self, p: Permission) -> bool {
        self.grants
            .iter()
            .any(|g| g.on == Target::Everywhere && g.permissions.contains(&p))
    }

    /// Where the user may use this permission.
    pub fn reach(&self, p: Permission) -> Reach {
        if self.can_everywhere(p) {
            return Reach::Everywhere;
        }
        let mut groups = BTreeSet::new();
        for g in &self.grants {
            if let (Target::Groups(ids), true) = (&g.on, g.permissions.contains(&p)) {
                groups.extend(ids.iter().copied());
            }
        }
        Reach::Groups(groups)
    }

    /// Whether the user may use `p` on this host, given every host group's
    /// members (`HostGroups::membership`). Scope is checked by the caller.
    pub fn allows_host(&self, p: Permission, host: i64, members: &HashMap<i64, BTreeSet<i64>>) -> bool {
        match self.reach(p) {
            Reach::Everywhere => true,
            Reach::Groups(groups) => groups
                .iter()
                .any(|g| members.get(g).is_some_and(|m| m.contains(&host))),
        }
    }

    /// Narrows the owner's access to what a token with this scope may do.
    /// Never widens it: the site scope stays the owner's.
    #[must_use]
    pub fn limit_to(mut self, scope: TokenScope) -> Self {
        match scope {
            TokenScope::Read => {
                self.admin = false;
                self.grants.clear();
            }
            TokenScope::Write => {
                self.admin = false;
                for g in &mut self.grants {
                    g.permissions.retain(|p| !ADMIN_ONLY.contains(p));
                }
                self.grants.retain(|g| !g.permissions.is_empty());
            }
            TokenScope::Assistant => return self.for_assistant(),
            TokenScope::Admin => {}
        }
        self
    }

    /// What an AI assistant may do with this access: never more, and
    /// nothing with people, secrets or who watches what
    /// (`v2/docs/dev/ai-assistants.md`).
    #[must_use]
    pub fn for_assistant(mut self) -> Self {
        self.admin = false;
        for g in &mut self.grants {
            g.permissions.retain(|p| !NOT_FOR_ASSISTANTS.contains(p));
        }
        self.grants.retain(|g| !g.permissions.is_empty());
        self
    }

    /// The keys of the permissions held anywhere, in registry order.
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

    fn everywhere(perms: &[Permission]) -> Grant {
        Grant {
            permissions: perms.iter().copied().collect(),
            on: Target::Everywhere,
        }
    }

    #[test]
    fn tokens_never_widen_access() {
        let admin = Access {
            user_id: 1,
            roles: vec![RoleRef {
                id: 1,
                name: "Administrator".to_owned(),
            }],
            admin: true,
            grants: vec![everywhere(
                &PERMISSIONS.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            )],
            scope: Scope::All,
            start_page: None,
        };
        let read = admin.clone().limit_to(TokenScope::Read);
        assert!(!read.admin && read.grants.is_empty());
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
            grants: Vec::new(),
            scope: Scope::Folders {
                roots: vec![2],
                visible: [2].into_iter().collect(),
            },
            ..admin
        };
        let a = viewer.limit_to(TokenScope::Admin);
        assert!(a.grants.is_empty() && !a.scope.is_all());
        for s in [TokenScope::Read, TokenScope::Write, TokenScope::Admin] {
            assert_eq!(TokenScope::from_key(s.key()), Some(s));
        }
    }

    #[test]
    fn grants_reach_their_host_groups_only() {
        // Network admin: change devices and edit inventory on group 10
        // (network devices); work on problems everywhere.
        let net = Access {
            user_id: 2,
            roles: Vec::new(),
            admin: false,
            grants: vec![
                Grant {
                    permissions: [Permission::DevicesConfigure, Permission::InventoryEdit]
                        .into_iter()
                        .collect(),
                    on: Target::Groups([10].into_iter().collect()),
                },
                everywhere(&[Permission::ProblemsAct]),
            ],
            scope: Scope::All,
            start_page: None,
        };
        let members: HashMap<i64, BTreeSet<i64>> = [
            (10, [100, 101].into_iter().collect()),
            (20, [200].into_iter().collect()),
        ]
        .into_iter()
        .collect();
        assert!(net.can(Permission::DevicesConfigure));
        assert!(!net.can_everywhere(Permission::DevicesConfigure));
        assert!(net.allows_host(Permission::DevicesConfigure, 100, &members));
        assert!(!net.allows_host(Permission::DevicesConfigure, 200, &members));
        assert!(!net.allows_host(Permission::ServersAct, 100, &members));
        assert!(net.allows_host(Permission::ProblemsAct, 200, &members));
        assert_eq!(net.reach(Permission::ServersAct), Reach::Groups(BTreeSet::new()));
        assert_eq!(
            net.permission_keys(),
            vec!["inventory.edit", "problems.act", "devices.configure"]
        );
        // A stored host-group grant never carries non-host permissions.
        let g = Grant::from_stored(&roles::Grant {
            permissions: vec![
                "users.manage".to_owned(),
                "servers.act".to_owned(),
                "nope".to_owned(),
            ],
            everywhere: false,
            host_groups: vec![20],
        });
        assert_eq!(g.permissions, [Permission::ServersAct].into_iter().collect());
    }
}
