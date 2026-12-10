# Roles and site scopes (task B6)

What a user may do (role, permissions) and where (scope). Code:
`crates/sentinel-server/src/access.rs` (the one helper every handler uses),
`crates/sentinel-store/src/roles.rs`, `migrations/0011_roles.sql`. Tests:
`crates/sentinel-server/tests/scopes.rs`.
User-facing: `v2/help/users-and-roles.md`.

## Model

- `roles`: built-ins 1 Administrator (`built_in = 'admin'`), 2 Operator,
  3 Viewer (`sentinel_store::roles::{ADMIN, OPERATOR, VIEWER}`); custom
  roles from id 4. `permissions TEXT[]` holds keys from
  `access::PERMISSIONS` (validated on write; the Administrator's array is
  empty and it has every permission in code).
- `users.role_id` (default Viewer, `ON DELETE RESTRICT`). One role per
  user. Migration 0011 makes the first-run admin (else the lowest user id)
  an Administrator.
- `user_scopes(user_id, folder_id)`: scope roots. None = everywhere.
  Administrators are never scoped. `folder_id` is `RESTRICT`, and
  `Folders::delete` refuses a folder in anyone's scope or an open
  invitation's (`FolderError::InScope`, 409).
- `invitations.role_id` and `scope_folder_ids` carry access to the account
  made on accept (`roles::set_new_user_access`); a scope folder deleted
  meanwhile makes the link invalid.

## Enforcing it

Handlers take `api::auth::Caller` (a `CurrentUser` plus `Access`, loaded
per request, so a change applies to the next request even before the
session ends):

```rust
pub async fn update(State(s): State<AppState>, user: Caller, ...) -> Result<..., ApiError> {
    user.require(Permission::InventoryEdit)?;        // 403 without it
    Hosts::new(s.store).update(&user.access.scope, id, ...).await
}
```

- `Scope::All` or `Scope::Folders { roots, visible }` (`visible` = roots
  and everything below them, one recursive query per request).
- **Every service method that reads or changes scoped things takes
  `&Scope`.** Out of scope is "not found" (404, or 422 "folder was not
  found" for a folder named in a body), never 403, so existence does not
  leak. Lists filter.
- A scoped user cannot move or delete their scope roots
  (`FolderError::ScopeRoot`, 409) or create a top-level folder.
- Later scoped things (problems, maps, reports, flows) must take `&Scope`
  the same way: filter by the host's or folder's id in `scope.visible`.
- `/auth/me` returns `access: {role_id, role, admin, permissions, scope}`
  for the UI to hide what the user cannot do (the server still checks).

## Managing access (`users.manage`)

The endpoints to manage roles, users' access and invitations arrive in B6
part 2 (`/api/v2/users`, `/roles`, `/permissions`). The store side is
ready in `sentinel_store::roles`: `insert`/`update`/`delete` roles,
`set_user_access` (bumps `users.token_version`, so the user's sessions
end), `lock_admins` and `other_admins` for the last-administrator rule.
API tokens (B8) must never exceed the owner's current access.

`users.is_admin` does not exist in v2: "administrator" is `role_id = 1`.
