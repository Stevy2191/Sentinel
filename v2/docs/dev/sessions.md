# Sessions (developer notes)

Code: `crates/sentinel-server/src/api/auth.rs` (cookie, extractors,
endpoints) and `crates/sentinel-store/src/sessions.rs`. Schema:
`migrations/0004_sessions.sql`. Tests: `crates/sentinel-server/tests/sessions.rs`.
User-facing: `v2/help/signing-in.md`.

## Protecting a handler

Take `CurrentUser` as an argument:

```rust
async fn list_hosts(State(state): State<AppState>, CurrentUser(me): CurrentUser) -> Result<..., ApiError>
```

- No or invalid session: 401 `unauthorized`.
- User must change their password first: 403 `password_change_required`.
- `me.actor()` and `me.origin()` give the audit `Actor` and `Origin`.

`SignedIn` is the same without the password-change check; only the auth
endpoints use it. Handlers that need a permission or read scoped things
take `Caller` instead (see `roles.md`).

## The cookie

- Token: 32 random bytes, base64url (43 characters). The database stores
  only SHA-256 of it (`sessions.token_hash`), so a database copy cannot be
  used to sign in.
- `HttpOnly; SameSite=Strict; Path=/; Max-Age=30 days`. Over HTTPS
  (`ClientInfo::https`, so behind a trusted proxy too) the name is
  `__Host-sentinel_session` and `Secure`; over plain HTTP it is
  `sentinel_session` without `Secure` (browsers would drop it). Only the name
  that fits the connection is read (another server of the same domain can set the
  plain one, but never a `__Host-` one); sign-out clears both.
- `SameSite=Strict` is fine for a single-page app: links from email open
  the page without the cookie, and its API calls (same site) carry it.
- Login CSRF is covered by `csrf_layer` (A5): sign-in is a POST.

## Validity

A session is valid when (one query, `Store::active_session`):

- `expires_at > now()` (30 days, slid on use; 12 hours and not slid for
  Active Directory and Microsoft accounts),
- used within `security.session_idle_minutes` (default 480; 0 = off),
- `token_version` equals the user's (bumped by password changes, and by
  role changes and admin actions in later tasks),
- the user is not disabled; deleting a user deletes its sessions.

Use is recorded at most once a minute (`stale`), to keep writes down. An
hourly task in `main.rs` deletes expired and revoked sessions.

## Endpoints

| Route | What |
| --- | --- |
| `POST /api/v2/auth/sign-in` | `{username, password}`; starts a session waiting for the second step (`next`: `mfa` or `mfa_setup`; `done` for an account that needs none, with a full session; `second_steps`: `{authenticator, passkey}`); 401 `invalid_credentials` for wrong, unknown or locked (one message), 403 `account_disabled` only after a right password |
| `POST /api/v2/auth/sign-out` | Ends this session (pending ones too); always 204 and clears the cookie |
| `/api/v2/auth/mfa/*` | The second step, authenticator setup, recovery codes (see `mfa.md`) |
| `POST /api/v2/auth/sign-out-everywhere` | Deletes all of the user's sessions (API tokens are kept) |
| `GET /api/v2/auth/sessions`, `DELETE .../{id}`, `POST /api/v2/auth/sign-out-others` | The user's own signed-in browsers (`api/profile.rs`). Never includes sessions waiting for the second step; someone else's id is 404 |
| `GET /api/v2/auth/me` | The signed-in user, their access and preferences (works while a password change is pending) |
| `PATCH /api/v2/auth/preferences` | Changes the preferences sent; `null` goes back to the default (`accounts/preferences.rs`) |
| `POST /api/v2/auth/password` | `{current_password, new_password}`; 422 with `fields`; ends every other session and sets a new cookie here |

## The second step (B3)

Sign-in is two steps; see `mfa.md`. A session waiting for the second step
(`mfa_pending`) is refused by `SignedIn` with 401 `mfa_required`. The
wrong-current-password check on `/auth/password` counts toward lockout, so
a stolen session cannot be used to guess the password.
