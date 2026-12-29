# HTTP API (developer notes)

Code: `crates/sentinel-server/src/api/` (router, errors, request ids) and
`src/web.rs` (web UI). Tests: `crates/sentinel-server/tests/api.rs`.
User-facing article: `v2/help/api.md`.

## Routes

| Path | What |
| --- | --- |
| `/health` | Liveness for container health checks: no database, always fast |
| `/api/v2/health` | Health including a database ping (2 s timeout); `degraded` when it fails |
| `/api/v2/openapi.json` | The OpenAPI document, generated from the handlers |
| `/api/v2/auth/*` | Sign-in, sign-out, password change, MFA, passkeys, password reset and invitation links (see `sessions.md`, `mfa.md`, `passkeys.md`, `invitations.md`) |
| `/api/v2/folders` | Folders, sites and inherited settings (see `folders.md`) |
| `/api/v2/hosts` | Hosts, their state and host overrides (see `hosts.md`) |
| `/api/v2/services` | One service; a host's services are under `/hosts/{id}/services` (see `services.md`) |
| `/api/v2/tags`, `/api/v2/labels` | Tag groups, Needs a look, label keys (see `tags.md`) |
| `/api/v2/host-groups` | Host groups (see `host-groups.md`) |
| `/api/v2/rule-sets`, `/api/v2/rules` | Thresholds and settings (see `rules.md`) |
| `/api/v2/users`, `/api/v2/roles`, `/api/v2/permissions` | Users, roles and invitations (see `roles.md`) |
| `/api/v2/tokens` | API tokens (see `api-tokens.md`) |
| `/api/v2/setup` | First-run setup (see `first-run-setup.md`) |
| `/api/v2/*` (anything else) | JSON `not_found` / `method_not_allowed` errors, never HTML |
| everything else | The web UI (see below) |

## Adding an endpoint

1. Write the handler in a module under `src/api/`, returning
   `Result<Json<T>, ApiError>`. Read bodies with `ApiJson<T>` (JSON only:
   other content types get 415, which is part of the CSRF defense).
2. Give it `#[utoipa::path(...)]` with the full path (`/api/v2/...`), a tag
   and every response; derive `utoipa::ToSchema` on its types.
3. Add it to `routes()` and to `paths(...)` in `ApiDoc`. The test
   `openapi_describes_the_api_and_every_documented_path_is_served` fails if
   a documented path is not routed.
4. Shared state is `AppState` (store, settings, accounts, web dir, trusted
   proxies). Protected handlers take `Caller` (session or API token, with
   permissions and scope; see `roles.md`, `api-tokens.md`), or `CurrentUser`
   for session-only account endpoints (see `sessions.md`). Read settings per
   use through `state.settings`.

## Errors

One shape everywhere:

```json
{"error": {"code": "validation_failed", "message": "Some fields need attention.",
           "fields": {"name": "Required."}, "request_id": "3f2a..."}}
```

| `ApiError` | Status | `code` |
| --- | --- | --- |
| `BadRequest(msg)` | 400 | `bad_request` |
| `Validation(fields)` | 422 | `validation_failed` |
| `Unauthorized` | 401 | `unauthorized` |
| `InvalidCredentials` | 401 | `invalid_credentials` |
| `AccountDisabled` | 403 | `account_disabled` |
| `PasswordChangeRequired` | 403 | `password_change_required` |
| `MfaRequired` | 401 | `mfa_required` |
| `StepUpRequired` | 403 | `mfa_step_up_required` |
| `Forbidden` | 403 | `forbidden` |
| `CrossSite` | 403 | `cross_site_request` (CSRF defense, see `security.md`) |
| `NotFound(msg)` | 404 | `not_found` |
| `MethodNotAllowed` | 405 | `method_not_allowed` |
| `Conflict(msg)` | 409 | `conflict` |
| `UnknownDevice(fields)` | 409 | `unknown_device`; `fields` say which device (see [credentials.md](credentials.md#a-persons-own)) |
| `PayloadTooLarge` | 413 | `payload_too_large` |
| `UnsupportedMediaType` | 415 | `unsupported_media_type` |
| `RateLimited` | 429 | `rate_limited` |
| `TooManySignIns(seconds)` | 429 | `rate_limited`, with `Retry-After` |
| `Internal(detail)` | 500 | `internal` |
| `Unavailable(msg)` | 503 | `unavailable` |

- `message` is shown to people as-is: plain US English, no internals.
- `ApiError::internal(e)` logs `e` (with the request id) and sends only a
  generic message. Never put database errors, addresses or credentials in
  any other variant's message.
- Something the caller may not see is `NotFound`, not `Forbidden`, so its
  existence does not leak (site scopes, see `roles.md`).
- `request_id` is the plan's `{error:{code,message,fields?}}` plus one
  field, so support can find the log lines.

## Request ids and logs

`api::request::middleware` runs on every request:

- Uses the incoming `x-request-id` only if it is 8 to 64 characters of
  `[A-Za-z0-9._-]` (so it cannot inject text into logs); otherwise
  generates 32 random hex characters.
- Puts the id in the `x-request-id` response header, in error bodies (a
  task-local, `current_request_id()`), as a `RequestId` request extension,
  and on the `request` tracing span, so every log line written while
  handling the request carries it.
- Logs one line per request: method, path **without the query string**
  (queries can hold tokens), status, milliseconds. 5xx are warnings.

## Body size

`DefaultBodyLimit` is 1 MiB (`api::MAX_BODY`) for the API. An endpoint that
needs more (an import) sets its own limit on its route.

## Web UI

`web::serve` is the fallback for every non-API path, from
`SENTINEL_WEB_DIR` (default `/usr/share/sentinel/web`; for development,
point it at `v2/web/dist` after `npm run build`).

- A last path part with a `.` is a file: served if present, else 404.
- Any other path gets `index.html` (client-side routes survive a reload).
- `/assets/*` gets `Cache-Control: public, max-age=31536000, immutable`
  (Vite puts content hashes in those names); everything else `no-cache`.
- Only GET and HEAD; without a built UI, pages say how to install it.
- Security headers (CSP, frame denial, HSTS) are task A5.
