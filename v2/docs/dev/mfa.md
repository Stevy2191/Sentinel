# Multi-factor sign-in (developer notes)

Code: `crates/sentinel-server/src/accounts/{totp,mfa}.rs`, endpoints in
`src/api/auth.rs`, store in `crates/sentinel-store/src/mfa.rs`. Schema:
`migrations/0005_mfa.sql`. Tests: `crates/sentinel-server/tests/mfa.rs`.
User-facing: `v2/help/two-step-sign-in.md`.

## Who needs one

`users.second_step_required` (default true). An administrator changes it with
`PUT /users/{id}` (local accounts only; left out, it stays). First-run setup
creates its admin with false. Migration 0180 also sets it to false for a
first admin who had not set a second step up yet. Where it is false, a right password starts a
full session at once (`next: "done"`), whatever second steps exist. Setting up
a first authenticator or passkey sets it to true
(`accounts::mfa::require_from_now_on`) and returns recovery codes.
Microsoft accounts ignore it (`microsoft-sign-in.md`).

## Flow

1. `POST /auth/sign-in` checks the password and starts a session with
   `mfa_pending = true` (10-minute lifetime). The answer says
   `next: "mfa"` (an authenticator or a passkey is set up) or
   `next: "mfa_setup"`, and `second_steps` says which of the two the
   account has, so the UI asks only for those. It is sent only after a
   right password. The step-up dialog reads the same from `GET /auth/mfa`.
2. A pending session is accepted only by the `MfaPending` extractor
   (`/auth/mfa/verify`, `/auth/mfa/authenticator`, `.../confirm`, and
   sign-out) and the passkey endpoints (`passkeys.md`). `SignedIn`/`CurrentUser` answer 401 `mfa_required`.
3. On success the pending session is **deleted and a new full session
   created** (new token, `mfa_at = now()`), so a token seen before the
   second step is worth nothing after it.

## TOTP

- RFC 6238, HMAC-SHA1, 6 digits, 30 s, one step of drift each way
  (`totp.rs`, tested against the RFC vectors). 160-bit secrets.
- Secrets are sealed with the `KeyRing` (`Settings::keys()`), context
  `mfa_totp:<user id>`, stored in `mfa_totp.secret_sealed`.
- **Replay:** `last_used_step` holds the newest step accepted;
  `use_totp_step` updates it only when the new step is greater, in one
  `UPDATE`, so two requests with the same code cannot both pass.
- Setup: `begin_totp` stores an unconfirmed secret (replacing an
  unconfirmed one); `confirm_totp` needs a code and returns 10 recovery
  codes. A confirmed secret cannot be replaced through the API (admin
  reset is `POST /users/{id}/second-step/reset`, see `roles.md`).

## Recovery codes

80 random bits each, shown as `xxxx-xxxx-xxxx-xxxx`; stored as SHA-256
of the lowercase letters and digits (so dashes, spaces and case do not
matter). One use each (`used_at`).

## Lockout

5 wrong second steps in a row (`users.failed_mfa`) lock the account for
15 minutes through the same `locked_until` as passwords. A pending session
that hits the lock is deleted. Only a right second step clears the count: a
right password does not, or someone who knows it could try codes forever.

## Step-up

`RecentMfa` extractor: a `CurrentUser` whose session passed the second
step within `STEP_UP_SECONDS` (5 minutes), else 403
`mfa_step_up_required`. The UI asks for a code and calls
`POST /auth/mfa/step-up`, which sets `sessions.mfa_at`, then retries.
An account that needs no second step sends its `password` there instead
(`accounts::mfa::password_confirms`; also for a session from before the step
was turned on, with none set up yet), with the lockout of sign-in and audited
as `auth.mfa` with method `password`. `GET /auth/mfa` says so (`password`).
People from Microsoft can confirm there instead
(`microsoft-sign-in.md`). `GET /auth/mfa` says whether a session is
`recent`, and whether it can confirm with `microsoft`.
Use `RecentMfa` for every write feature that the plan says needs "MFA
again before this action".

## Changing the authenticator app

`POST /auth/authenticator` and `.../confirm` (`api/profile.rs`, both
`RecentMfa`) add an app to an account that has only passkeys, or replace
the one in use. A replacement waits in `mfa_totp.replacement_sealed`; the
current secret works until a code from the new one is confirmed. Recovery
codes are not touched. `/auth/mfa/authenticator` is only for the first
second step, during sign-in.

## Audit actions

`auth.mfa` (success, failure, denied; `detail.method` authenticator,
recovery_code or password), `auth.mfa_enrolled` (`detail.replaced`), `auth.recovery_codes_regenerated`,
`auth.lockout` (`detail.step = "mfa"`).
