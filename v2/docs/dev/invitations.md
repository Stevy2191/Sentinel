# Invitations, password reset and email (developer notes)

Code: `crates/sentinel-server/src/accounts/links.rs` (service on
`Accounts`), `src/mail.rs` (sender), public endpoints in
`src/api/links.rs` (merged into `/api/v2/auth`), store in
`crates/sentinel-store/src/links.rs`. Schema:
`migrations/0007_invitations_resets.sql`. Tests:
`crates/sentinel-server/tests/links.rs`. User-facing:
`v2/help/invitations-and-password-reset.md`.

## Links

- Tokens are 256 random bits, base64url; the database keeps only the
  SHA-256 (`token_hash`).
- Links are built from `general.external_url` only. If it is not set,
  invitations and reset requests are refused (409): building the link from
  the request's `Host` would let anyone who asks for a reset choose where
  the victim's link points.
- The token is after `#` (`/invite#token=...`, `/reset-password#token=...`),
  so loading the page does not send it to the server or a proxy log; the
  page posts it.
- Invitations last 7 days, reset links 60 minutes (`INVITATION_DAYS`,
  `RESET_MINUTES`).

## Invitations (#19)

An invitation row holds the account to create (user name, display name,
email); no user row exists until it is accepted. `invite`:

1. validates names, refuses a user name or email already used by an
   account, or a user name held by another open invitation;
2. in one transaction, revokes open invitations to the same email,
   inserts the new one and audits `invitation.create`;
3. **sends the email before committing**, so a failed send leaves nothing.

`accept_invitation` checks the password rules first (with the invited user
name), then in one transaction **claims** the invitation (`UPDATE ...
SET accepted_at = now() WHERE ... accepted_at IS NULL ... RETURNING`) and
creates the user. A second accept, at the same time or later, finds no row
to claim (422 `fields.token`). The unique user name and email indexes
catch an account created meanwhile some other way (409). The new user then
signs in normally and sets up the second step.

Sending (and revoking) invitations is an admin action:
`/api/v2/users/invitations` (see `roles.md`). The invitation carries the
role and scope the account gets.

## Password reset (#81)

`POST /auth/password-reset {login}` answers 202 at once and does the work
in a background task, so neither the answer nor its timing says whether an
account exists. A link is sent only to a local, enabled account that has an
email address, matched by user name or email (any case). Limits: 3 links
per account per hour, 10 per requesting address per hour (counted in
`password_resets`); over a limit nothing is sent and
`auth.password_reset_request` is audited as denied. A new link ends the
account's earlier unused ones.

`finish_password_reset` checks every password rule, including no reuse of
the last five, **before** using the link (a refused password leaves the
link working), then in one transaction claims the link, sets the password
(`users::set_password`: bumps `token_version`, so every session and token
ends, and clears the password lockout) and ends the account's other links.
It never signs in and never skips the second step.

## Email

`Mailer::Smtp` reads `smtp.*` on every send (lettre, rustls with the
system's trusted certificates, 20-second timeout). `smtp.security` is
`starttls` (default, port 587), `tls` (implicit TLS, 465) or `none`
(local relays only). `Mailer::capture()` keeps messages in memory for
tests (`Accounts::with_mailer`). The SMTP test in `tests/links.rs` runs a
tiny fake server on a local port; `web/e2e/settings.changes.spec.ts` counts
what arrives there after one press of the test button. Every message gets a
`Message-ID` in the sender's domain: lettre adds none by itself.
Alerts go through the same `Mailer` (`alerts/deliver.rs`).

## Audit actions

`invitation.create`, `invitation.accept` (plus a `config_changes` row for
the new user), `invitation.revoke`, `auth.password_reset_request`
(success `sent`, failure `no_such_account`, denied `rate_limited`),
`auth.password_reset`.
