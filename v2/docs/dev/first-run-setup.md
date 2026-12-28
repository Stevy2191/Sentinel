# First-run setup (developer notes)

Code: `crates/sentinel-server/src/setup.rs` (service), endpoints in
`src/api/setup.rs`, store in `crates/sentinel-store/src/first_run.rs`.
Schema: `migrations/0010_first_run.sql`. Tests:
`crates/sentinel-server/tests/setup.rs`. User-facing:
`v2/help/first-run-setup.md`.

## State

`first_run` has one row: the setup code's hash, wrong tries, the first
admin (`admin_user_id`), `account_created_at` and `completed_at`. The
migration marks a database that already has users as set up.
`Setup::step()` gives `account` (no account at all), `continue` (an
account exists, the optional steps are open) or `done`. The web UI routes
to `/setup` or sign-in from `GET /api/v2/setup`.

## The setup code

A server that starts with no accounts makes a code (8 characters from an
alphabet without look-alikes, shown as `XXXX-XXXX`), stores its SHA-256
(normalized: upper case, no dashes or spaces) and logs it once with
`tracing::warn!` (`setup_code` field). Every start replaces it, as does
`sentinel-server setup-code` (prints it). Five wrong tries replace it and
log the new one; every wrong try is audited (`setup.admin_create`,
`denied`). This stops whoever reaches a new server first from claiming
it; no account exists yet, so there is nothing else to check.

## A backup instead

`POST /setup/restore/uploads` takes the code, with the same limits, and begins
the upload of a backup; see [backups.md](backups.md#the-page).

## Creating the admin

`Setup::create_admin` locks the `first_run` row, refuses if any user
exists or the code is wrong, creates the account with
`Accounts::create_local` (all password rules), records it and drops the
code, all before the row lock is released, so two requests cannot both
win. The endpoint then starts an MFA-pending session and answers like
sign-in with `next: "mfa_setup"`. The second step and recovery codes use
the normal endpoints (`/auth/mfa/authenticator...` or
`/auth/passkeys/register/...`; see `mfa.md`, `passkeys.md`). Offer the
passkey only if `register/start` succeeds (it needs the external URL or a
host name over HTTPS).

## The optional steps

`/setup/basics` and `/setup/finish` take `CurrentUser` (a full session,
second step done) and only the recorded admin, until `completed_at`.
Basics write `general.server_name` (new setting), `general.external_url`
and the root folder's `time_zone` through the normal audited paths. Steps
3 and 4 have no endpoints of their own: the UI uses `POST /hosts` now;
subnet scans (phase 4) and alert channels (phase 2) add theirs.

B6 must give `first_run.admin_user_id` the Admin role (and a database set
up before B6 has only that kind of account). Never ask for Active
Directory in setup (plan D5).
