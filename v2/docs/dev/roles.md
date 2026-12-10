# Roles and site scopes (task B6)

What a user may do (role, permissions) and where (scope). Code:
`crates/sentinel-server/src/access.rs` (the one helper every handler uses),
`src/roles.rs` (managing roles, users' access and invitations),
`src/api/users.rs` (endpoints), `crates/sentinel-store/src/roles.rs`,
`migrations/0011_roles.sql`. Tests: `crates/sentinel-server/tests/scopes.rs`
(enforcement) and `tests/roles.rs` (management).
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

| Endpoint | What |
| --- | --- |
| `GET /permissions` | the permission registry |
| `GET`, `POST /roles`; `PUT`, `DELETE /roles/{id}` | built-ins: 409 on change |
| `GET /users` | accounts with role, scope (with paths), MFA, last sign-in |
| `PUT /users/{id}/access` | `{role_id, scope: [folder ids]}` |
| `GET`, `POST /users/invitations`; `DELETE /users/invitations/{id}` | invite with `{username, display_name, email, role_id, scope}` |

Reads need `users.manage`; changes also need a second step in the last
`STEP_UP_SECONDS` (403 `mfa_step_up_required`).

Rules (in `roles::Roles`):

- **Nobody grants more than they have.** A non-admin may only give roles
  whose permissions they hold (never Administrator), only scopes inside
  their own (an unscoped grant only if they are unscoped), may only change
  users whose current access they could have given (so never an
  administrator), may only edit or delete roles within their permissions,
  and may only revoke invitations they could have sent. Violations: 403.
- **Last administrator:** `set_access` first locks every administrator's
  user row (`roles::lock_admins`, `FOR UPDATE`), so two demotions at once
  cannot both pass, then refuses (409) to demote the last enabled one.
- Changing a user's access or a role bumps `users.token_version` for those
  users: their sessions end. API tokens follow at once: their access is
  the owner's, loaded per request (see `api-tokens.md`).
- Audit: `record_change` with object `role` (before/after `RoleView`) and
  `user_access` (`{role_id, role, scope}`); invitations audit as in
  `invitations.md`.

`users.is_admin` does not exist in v2: "administrator" is `role_id = 1`.
