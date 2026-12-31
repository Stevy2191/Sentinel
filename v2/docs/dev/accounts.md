# Accounts (developer notes)

Code: `crates/sentinel-server/src/accounts/` (service, `password.rs`,
`breach.rs`) and `crates/sentinel-store/src/users.rs` (queries).
Schema: `migrations/0003_users.sql`. Tests: `crates/sentinel-server/tests/accounts.rs`.
User-facing: `v2/help/local-accounts.md`.

## Tables

- `users`: one row per account. `source` is `local`, `ad` or `entra`; a
  CHECK makes `password_hash` present exactly for local accounts. User
  `entra` accounts have an `external_id` ([microsoft-sign-in.md](microsoft-sign-in.md)), and so do
  `ad` accounts ([active-directory.md](active-directory.md)). User
  names are unique without regard to case (`users_username_lower`), as are
  emails. `token_version` is bumped to end every session and token of the
  user (B2 and B8 compare it). Roles and scopes come with B6.
- `password_history`: earlier hashes; `set_password` keeps the newest four,
  so with the current one the last five are refused.
- `breached_passwords`: the offline SHA-1 list.

## Passwords

- Argon2id with OWASP's parameters (`m=19456 KiB, t=2, p=1`), PHC strings.
  Hashing runs in `spawn_blocking`, at most one per CPU (up to 8) at once
  (a semaphore), so a flood of sign-ins queues instead of using all memory.
- A hash made with older parameters is replaced at the next successful
  sign-in (`upgrade_password_hash`, guarded by the old value; sessions are
  kept). Changing `Hasher::default` is therefore safe.
- Rules (`password::local_problems` and `Accounts::check_new_password`):
  14 to 256 characters (counted as characters), not containing the user
  name (3+ characters), not breached, not one of the last five. No
  composition rules (NIST SP 800-63B).
- Passwords travel as `SecretString` and are never logged or audited.

## The per-address limit (`address_limit.rs`)

30 failed sign-ins from one address within 10 minutes, and more from it get
429 with `Retry-After`, before any hashing. This stops one address from
trying many accounts, and a flood of sign-ins from filling the hashing
lanes (threat model, findings 4 and 5).

- Password and passkey sign-in both go through `auth::limited_sign_in`. A
  new way to sign in must too.
- An attempt counts from the moment it begins and is taken back when it
  works (`Attempt::forgive`), so tries sent all at once cannot overshoot.
  Signing in never clears other failures from the address.
- An IPv6 /64 counts as one address. Counts live in memory: a restart
  clears them, and at most 10,000 addresses are kept.
- The first refusal writes `auth.address_blocked`; the rest of a flood
  does not fill the audit log.
- The address is `ClientInfo::ip`. Behind a proxy that is not in
  `SENTINEL_TRUSTED_PROXIES`, everyone shares the proxy's address.

## Sign-in (`Accounts::check_password`)

1. Unknown or malformed user names run a dummy verification (same time as
   a real one) and return `Failed`.
2. A locked account returns `Locked(seconds)` without verifying.
3. A wrong password counts a failure; the 10th in a row locks for 15
   minutes and writes `auth.lockout`. Tries for one account take turns
   (`Turns`, in memory: one server), and the lock is read again at each
   turn, so tries sent at once cannot all be looked at before it locks.
4. A right password on a disabled account returns `Disabled` (only someone
   who knows the password learns the account is disabled).
5. Success clears the counters and sets `last_sign_in_at`. MFA (B3) is the
   next step; `failed_mfa` is already in the table for it.

Every attempt writes an `auth.password` audit entry (`success`, `failure`
or `denied`, with `detail.reason`). A name that is not a valid user name is
logged as `(not a user name)`, in case it was a password typed into the
wrong box.

The sign-in API (B2) should show one message for `Failed` and `Locked`
("wrong user name or password, or the account is locked for a while") so
the answer does not reveal which accounts exist.

## Breached-password check

`breach::BreachChecker`: offline list first; then, if
`security.breached_password_check_online` is on, `GET
{api}/range/{first 5 hex of SHA-1}` with `Add-Padding: true` (5 s timeout;
padding lines have count 0 and are ignored). If the online check fails or
is off, an existing offline list counts as "checked". With neither, the
status is `NotChecked` and the UI must say the password was not checked.
Tests point the checker at a local stand-in (`BreachChecker::with_api`).

The HTTP client is `reqwest` with rustls (aws-lc-rs provider; the ring
provider is deprecated in current rustls).
