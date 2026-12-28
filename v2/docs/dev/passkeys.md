# Passkeys (developer notes)

Code: `crates/sentinel-server/src/accounts/passkeys.rs` (ceremonies on
`Accounts`), endpoints in `src/api/passkeys.rs` (merged into
`/api/v2/auth`), store in `crates/sentinel-store/src/passkeys.rs`. Schema:
`migrations/0006_passkeys.sql`. Tests: `crates/sentinel-server/tests/passkeys.rs`.
User-facing: `v2/help/passkeys.md`.

Library: [webauthn-rs](https://docs.rs/webauthn-rs) 0.6 (pure Rust, no
OpenSSL) with `danger-allow-state-serialisation` (ceremony state is kept
in the database between the two calls) and `conditional-ui` (exposes the
discoverable, usernameless flow). Any FIDO2 authenticator works; user
verification (the device PIN or biometric) is required; attestation is not
checked, so no hardware key is ever required.

## Where passkeys work

A passkey is tied to a relying party id, which is a **host name**. The
origin used is `general.external_url` when set (so passkeys keep working
whichever address the admin used to add them), else the scheme and host
of the request (after trusted-proxy handling). Refused (409) when that is
an IP address, or plain HTTP to anything but `localhost`. Changing the
host name later makes existing passkeys stop working (users add new ones;
the password plus authenticator or recovery codes still work).

## Ceremonies

Each is two calls. `.../start` stores the webauthn-rs state in
`passkey_ceremonies` (random 256-bit id, 5-minute expiry, kind
`register`, `verify` or `sign_in`, owner user for the first two) and
returns `{ceremony, options}`; `options` is WebAuthn JSON for
`navigator.credentials.create()`/`.get()`. `.../finish` **takes** the row
(`DELETE ... RETURNING`), so each challenge is answered once, and checks
that the owner is the caller. Expired rows go in the hourly session purge.

Registration options ask for `residentKey: "preferred"` so devices that
can make a discoverable passkey do (needed for usernameless sign-in);
`excludeCredentials` lists the user's passkeys so an authenticator does
not register twice. The discoverable sign-in options have `mediation`
removed (webauthn-rs sets `conditional`): the page adds it back when it
uses autofill.

`users.webauthn_id` (random UUID) is the user handle passkeys store, so
the user id and name are never in the credential.

## Endpoints

| Endpoint | Who |
| --- | --- |
| `GET /auth/passkeys` | `CurrentUser` |
| `POST /auth/passkeys/register/start`, `.../finish` | a pending session whose account has **no** second step yet (then finish also completes sign-in and returns recovery codes), or a full session with a recent second step (else 403 `mfa_step_up_required`) |
| `DELETE /auth/passkeys/{id}` | `RecentMfa`; 409 if it is the last second step |
| `POST /auth/mfa/passkey/start`, `.../finish` | a pending session (finishes sign-in, new cookie) or a full one (records a step-up) |
| `POST /auth/passkey/sign-in/start`, `.../finish` | anyone; a verified passkey signs in fully |

## Rules that keep MFA honest

- At sign-in, adding a second step is allowed only when the account has
  none: a pending session of an account with a passkey cannot set up an
  authenticator app, and vice versa. Both `confirm_totp` and
  `passkey_register_finish` lock the user row (`users::lock`) and check
  inside the transaction, so racing requests cannot both pass.
- The last second step cannot be removed (row lock again).
- A failed passkey check counts toward the same MFA lockout (5 in a row,
  `users.failed_mfa`) as wrong codes; a locked account cannot sign in with
  a passkey either.
- A passkey alone is both steps (possession plus the device's own user
  verification), so passwordless sign-in starts a full session.
- After each use, `update_credential` stores the new signature counter
  and backup state, and `last_used_at` is set.

## Audit actions

`auth.passkey_added`, `auth.passkey_removed`, `auth.mfa` with
`detail.method = "passkey"`, and `auth.passkey_sign_in` (success,
failure with `reason` `no_challenge`/`unknown_passkey`/`not_verified`,
denied for `locked`/`disabled`).

## Testing

`webauthn-authenticator-rs`'s `SoftPasskey` (dev-dependency) plays the
authenticator; the test plays the browser. It cannot store a
discoverable passkey, so the usernameless test fills `allowCredentials`
and the `userHandle` the way a browser with a stored passkey would; the
signature still covers everything the server checks.
