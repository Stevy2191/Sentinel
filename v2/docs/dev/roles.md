# Roles, grants and site scopes (tasks B6 and B9)

What a user may do (role, permissions) and where (scope). Code:
`crates/sentinel-server/src/access.rs` (the one helper every handler uses),
`src/roles.rs` (managing roles, users' access and invitations),
`src/api/users.rs` (endpoints), `crates/sentinel-store/src/roles.rs`,
`migrations/0011_roles.sql`, `0016_role_grants.sql`. Tests: `crates/sentinel-server/tests/scopes.rs`
(enforcement), `tests/roles.rs` (management) and `tests/grants.rs`
(grants on host groups, several roles).
User-facing: `v2/help/users-and-roles.md`.

## Model

- `roles`: built-ins 1 Administrator (`built_in = 'admin'`), 2 Operator,
  3 Viewer (`sentinel_store::roles::{ADMIN, OPERATOR, VIEWER}`); custom
  roles from id 4.
- `roles.start_page` (0080): the page to open after signing in, checked
  like the preference of the same name. `UserAccess::start_page` picks one
  when a person has several roles: their own roles before built-in ones,
  then the lowest id. In the UI, `startPage` in `web/src/auth/session.ts`
  puts the person's own choice first, and opens the Overview instead of a
  page they may not see. Changing only this signs nobody out.
- `role_grants(role_id, position, permissions TEXT[], everywhere)` and
  `role_grant_groups(grant_id, host_group_id RESTRICT)`: a role is a list
  of grants (at most `MAX_GRANTS`), each giving permission keys from
  `access::PERMISSIONS` everywhere or on host groups. Only permissions with
  `on_hosts` (inventory.edit, problems.act, tools.use, devices.configure,
  servers.act) may be on host groups. The Administrator has no grants and
  every permission in code. `HostGroups::delete` refuses a group a grant
  uses (`HostGroupError::InRole`, 409).
- `user_roles(user_id CASCADE, role_id RESTRICT)`: several roles per user;
  the trigger `users_default_role` gives every new user Viewer. "Admin" =
  has role 1. Migration 0016 moved `users.role_id` and
  `roles.permissions` here (as everywhere grants) and dropped them.
- `user_scopes(user_id, folder_id)`: scope roots. None = everywhere.
  Administrators are never scoped. `folder_id` is `RESTRICT`, and
  `Folders::delete` refuses a folder in anyone's scope or an open
  invitation's (`FolderError::InScope`, 409).
- For `ad` accounts both come from `directory_groups` alone
  (`active-directory.md`), and for `entra` accounts from `microsoft_groups`
  (`microsoft-sign-in.md`); setting them by hand is refused. The last
  administrator is counted among local accounts.
- `invitations.role_ids` and `scope_folder_ids` carry access to the account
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
- **Grants:** `Access.grants` holds every grant of every role (deny is not
  possible; grants only add). Checks on a host:
  - `user.require_on_host(&store, p, host)` (404 if the host is missing or
    out of scope, 403 if no grant reaches it) and `require_on_hosts` for
    several. Group membership comes from `HostGroups::membership`.
  - `user.require_everywhere(p)` for changes that reach many hosts:
    folders, folder tags, host groups.
  - `user.require_all_sites(p)` for what shows or changes every site at
    once, such as alert channels and earlier versions: also refuses people
    who are limited to some sites.
  - `user.require(p)` = the permission anywhere (for lists and
    pages that then filter).
  - `Hosts::create` checks after the insert, in the same transaction, that
    the new host is in a group the caller may edit (`HostError::NotYours`,
    403). A per-host check before a change is enough because a caller can
    only change hosts they control, and host groups have no negation.
  - Reads are not grants: anyone sees everything in scope.
- `/auth/me` returns `access: {roles, admin, permissions, grants, scope, tokens, start_page}`
  for the UI to hide what the user cannot do (the server still checks).

## Managing access (`users.manage`)

| Endpoint | What |
| --- | --- |
| `GET /permissions` | the permission registry |
| `GET`, `POST /roles`; `PUT`, `DELETE /roles/{id}` | built-ins: only `start_page` can change, else 409 |
| `GET /users` | accounts with role, scope (with paths), MFA, last sign-in |
| `POST /users` | a local account with a first password its owner must change (`{username, display_name, email, password, role_ids, scope}`) |
| `PUT /users/{id}` | `{display_name, email, disabled, second_step_required}`; name, email and second step only on local accounts; `second_step_required` can be left out |
| `DELETE /users/{id}` | 409 unless the account is disabled; 204 |
| `POST /users/{id}/password` | a new first password; ends sessions, lockout and open reset links |
| `POST /users/{id}/second-step/reset` | deletes the authenticator app, passkeys and recovery codes; ends sessions |
| `PUT /users/{id}/access` | `{role_ids, scope: [folder ids]}` (`role_id` accepted for one) |
| `GET`, `POST /users/invitations`; `DELETE /users/invitations/{id}` | invite with `{username, display_name, email, role_ids, scope}` |

Reads need `users.manage`; changes also need a person: API
tokens get 403.

Rules (in `roles::Roles`):

- **Nobody grants more than they have.** A non-admin may only give roles
  whose grants are within theirs (`roles::within`: each permission they
  hold everywhere, or on host groups their own grants cover) (never Administrator), only scopes inside
  their own (an unscoped grant only if they are unscoped), may only change
  users whose current access they could have given (so never an
  administrator), may only edit or delete roles within their permissions,
  and may only revoke invitations they could have sent. Violations: 403.
- The same check (`Roles::check_may_change`) guards every change to an
  account, because whoever sets someone's password can sign in as them.
- One's own password, second step and `disabled` are refused here (409):
  the profile page asks for the current password.
- **Last administrator:** `set_access` (and disabling) first locks every administrator's
  user row (`roles::lock_admins`, `FOR UPDATE`), so two demotions at once
  cannot both pass, then refuses (409) to demote the last enabled one.
- Changing a user's access or a role bumps `users.token_version` for those
  users: their sessions end. API tokens follow at once: their access is
  the owner's, loaded per request (see `api-tokens.md`).
- **Deleting an account** needs it disabled first, which already refuses
  oneself and the last administrator. Foreign keys to `users` cascade (or
  set null for `invited_by`); a new table that points at `users` must pick
  one, never `RESTRICT`. The audit log has no foreign key: it keeps the
  actor's name, and finds a deleted target's name in its `user.delete`
  change.
- Audit: `record_change` with object `role` (before/after `RoleView`) and
  `user_access` (`{roles, scope}`); invitations audit as in
  `invitations.md`.

`users.is_admin` does not exist in v2: "administrator" is having role 1 in
`user_roles`. Roles take `grants`; a `permissions` list is shorthand for one
everywhere grant.

## The page

`web/src/pages/Users.tsx` with `web/src/users/`: `access.ts` (types,
queries, the draft of roles and sites; unit tested), `PeopleTab`,
`RolesTab`, `AddPerson`, `EditPerson`, `RoleDialogs`, `AccessFields`. The
tab is in the address (`?tab=roles`). "Only some sites" with none picked is
refused in the page, because an empty scope means everywhere. The Source
column shows once someone is not local. Browser tests:
`e2e/users.changes.spec.ts`.
