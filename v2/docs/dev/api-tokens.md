# API tokens (task B8, #71)

Code: `crates/sentinel-server/src/api_tokens.rs` (service),
`src/api/tokens.rs` (endpoints and the bearer check),
`src/api/auth.rs` (`Caller`, `Via`), `src/access.rs` (`TokenScope`,
`Access::limit_to`), `crates/sentinel-store/src/api_tokens.rs`,
`migrations/0012_api_tokens.sql`. Tests:
`crates/sentinel-server/tests/tokens.rs`. User-facing:
`v2/help/api-tokens.md`.

## Tokens

- `sntl_` + 32 random bytes in base64url (48 characters). The prefix lets
  secret scanners find leaked tokens. The database keeps only the SHA-256
  (`api_tokens.token_hash`, unique) and the first 9 characters
  (`prefix`) for lists. The token is returned once, by `POST /tokens`.
- Every token expires: 1 to 365 days, default 90 (`expires_at NOT NULL`).
  At most 25 working tokens per user (the user's row is locked while one
  is made).
- Revoked tokens leave lists at once; expired ones stay 30 days
  (`active: false`). Rows are kept for the audit trail.

## Authenticating

`Caller` (the extractor every permission- or scope-aware handler takes)
looks for `Authorization` first:

- Present: it alone decides. Not `Bearer <token>`, unknown, expired,
  revoked or a disabled owner: 401 (a cookie sent alongside is ignored,
  never a fallback). Owner must change password: 403
  `password_change_required`. A `read` token on anything but GET/HEAD: 403.
- Absent: the session cookie, as before (`Via::Session`).

`last_used_at` / `last_used_ip` are saved at most once a minute per token.

Endpoints that take `SignedIn` or `CurrentUser` (the `/auth/*` account
endpoints: me, password, MFA, passkeys, sign-out) are **sessions only**;
tokens get 401 there.

Then `Caller` loads the owner's access and refuses (403 `forbidden`) unless
`Access::may_have_tokens()`; see below.

## Who may have tokens

People with `api.use` (`Access::may_have_tokens`). Administrators have it
like every permission; no other built-in role does, so API access is off
until someone turns it on in a role. For everyone else:

- `POST /tokens` is 403 `forbidden`.
- Tokens they made under an earlier role are refused for everything,
  reading included. They are not revoked: like a turned-off owner's, they
  work again if the role comes back before they expire. An administrator
  can revoke them.
- They can still list and revoke their own through the API.

Tokens of someone from Microsoft are refused when they have not signed in
for 30 days (`microsoft-sign-in.md`), and those of someone from Active Directory
when it did not confirm them for 24 hours (`active-directory.md`).

`/auth/me` says it as `access.tokens`, so the page does not repeat the rule.

## Never more than the owner

`Access::load(owner)` runs on every request, then
`Access::limit_to(TokenScope)`:

| Scope | Permissions | `admin` |
| --- | --- | --- |
| `read` | none | false |
| `write` | owner's minus `users.manage`, `settings.manage`, `audit.view` | false |
| `assistant` | `Access::for_assistant()`, and only on `/mcp` ([ai-assistants.md](ai-assistants.md)); the rest of the API is 403 | false |
| `admin` | owner's | owner's |

The site scope is always the owner's. Role or scope changes, disabling the
owner, and revoking apply to the next request. `Caller::require_person`
refuses tokens (403 `forbidden`), so changes of users, roles and secrets,
and making tokens, need a person.

The CSRF layer lets requests without `Origin`/`Sec-Fetch-Site` through
(scripts); that is safe because such requests carry a bearer token, and
browsers cannot add `Authorization` cross-site without a CORS preflight,
which Sentinel never allows.

## Endpoints

| Endpoint | Who | What |
| --- | --- | --- |
| `GET /tokens` | anyone signed in, or a token | own tokens |
| `GET /tokens?all=true` | administrators | everyone's (with `username`) |
| `POST /tokens` | someone who may have tokens, in a session | `{name, scope, expires_in_days}` → 201 `{token, ...}` |
| `DELETE /tokens/{id}` | owner, administrators; a token only itself | 204; someone else's is 404 |

## The pages

`web/src/pages/ProfileTokens.tsx` (one's own, on the profile page, when
`access.tokens`) and `web/src/pages/Tokens.tsx` (`?all=true`, a page with
`admin: true` in `pages.ts`), both with `web/src/tokens/`. The new token lives only in the dialog that shows it
(`gcTime: 0`). Browser test: `e2e/tokens.changes.spec.ts`.

## Audit

`api_token.create` (name, scope, days, owner) and `api_token.revoke`.
Actions done with a token record `actor_kind = 'api_token'`,
`actor_id` = token id, `actor_name` = `"<user> (token <name>)"`.
