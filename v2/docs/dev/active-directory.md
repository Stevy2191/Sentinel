# Active Directory (tasks H4 and H5)

People sign in with their Windows password; groups in the directory say who and with what.
Code: `crates/sentinel-directory` (LDAPS, no database), `crates/sentinel-server/src/directory/`
(`groups.rs` who gets in, `people.rs` one account, `sync.rs` everyone, `sign_in.rs` a password),
`src/api/directory.rs`, `crates/sentinel-store/src/directory.rs`,
`migrations/0130_active_directory.sql`. Web: `settings/Directory.tsx`,
`settings/DirectoryGroupDialog.tsx`. Tests: `crates/sentinel-directory/tests/directory.rs`,
`crates/sentinel-server/tests/directory.rs`, `one_person_in_both` in `tests/microsoft.rs`,
`web/e2e/directory.last.spec.ts`. User-facing: `v2/help/active-directory.md`.

## Talking to it

- LDAPS only. There is no setting for plain LDAP or StartTLS, and ports 389 and 3268 are
  refused.
- The certificate is always checked: against the pasted ones, or without any against those of
  the system. A server's own certificate may be pasted too. `tls.rs` turns the TLS error into a
  sentence, since the certificate is what goes wrong most.
- Servers are tried in order. A refused account stops the search: the next server would count
  it as another wrong password.
- **An empty password never leaves Sentinel.** A server answers "yes" to a name without a
  password (an unauthenticated bind). Refused in `sign_in`, and again in `check_password`.
- What people type is escaped in filters (`ldap_escape`).
- Nested groups: the matching rule `1.2.840.113556.1.4.1941`, or the primary group, which
  `memberOf` does not tell.
- It only reads. The saved password goes only to the servers it was typed for: a new server or
  account needs it again (`settings.rs`).

## Who someone is

`users.external_id` is the `objectGUID`, which never changes and is never given to someone
else. Names and email follow the directory. A user name is the Windows name, or the long one
when that is taken, or the GUID; an email that another account has is left empty.
`directory_sid` is only for finding the same person at Microsoft.

A local account with the typed name wins. It is never turned into another kind.

## Who gets in

`directory_groups` maps a group, or one person, to roles, sites and a user group. Built-in
administrator groups and built-in accounts are refused (`Entry::refused`), and so are Domain
Users. Roles and sites are the union of all groups, as at Microsoft
([microsoft-sign-in.md](microsoft-sign-in.md)), and cannot be set by hand. The last
administrator is counted among local accounts.

## Keeping up

`sync::spawn` runs every 15 minutes, 5 after a failure, at start and when woken (settings or
groups changed). It reads everything, then writes everything in one transaction. **Half an
answer changes nobody**: a list cut short would sign people out. A group may have 2,000 people.

Someone who may not come in is "out" (`users.directory_out`: `disabled`, `expired`, `gone`,
`no_group`): no roles, sessions, alerts or tokens. The account stays. `directory_seen_at` is when
the directory last said yes; without one for 24 hours, API tokens and signing in with Microsoft
stop too, so an unreachable directory does not keep someone in for good.

The last failure is in `directory_sync`, on the card and in System health.

## Signing in

1. The person is looked up and must be in a group and in use, **before** the password is tried.
   So nobody can lock accounts that have nothing to do with Sentinel.
2. `begin_try` counts the try before it is made. Sentinel stops two short of the domain's own
   threshold (`limit`), at 10 at most, for the domain's window but 15 minutes at least and an hour
   at most. Tries sent all at once cannot overshoot.
3. The password is checked with a bind on a connection of its own.
4. The session waits for Sentinel's second step, always.

All refusals take at least a second while the directory is on and look the same. What is told
after a right password only: the password has expired, or the account cannot be used.

Sessions last 12 hours like those of Microsoft. A passkey alone does not sign in.

## One person in both

Entra Connect copies the SID, and the optional claim `onprem_sid` brings it. Both ways then lead
to one account of source `ad` with `microsoft_id` set (`people::account_of`):

- The Microsoft account was first: it becomes the directory's at the next sync, with its id,
  alerts and passkeys.
- A sync made an account nobody used yet: that one is deleted, the Microsoft one taken over.
- Both were used: the directory's stays, the other is turned off.

Someone known at Microsoft who has no second step here must use Microsoft
(`use_microsoft`): their second step is there, and a password alone must not be enough to set up
another.

## Local accounts only (H5)

`accounts/local.rs`. `security.local_networks` is checked at sign-in with a password and with a
passkey, and told only after the right password. A list without the address of whoever saves it is
refused. `security.admin_sign_in_notice` mails the other administrators when one with a local
account gets a full session.

## Audit

`auth.password` with `detail.reason` (`no_group`, `unknown_user`, `wrong_password`, `locked`,
`must_change`, `directory_refused`, `directory_locked`, `directory_unavailable`,
`directory_disabled`, `directory_expired`, `directory_gone`, `use_microsoft`, `network`),
`auth.directory_out`, and changes to `directory_group`. What a sync changes has the actor "Active
Directory".

## Trying it

`cargo run -p sentinel-simdevice -- directory 127.0.0.1:3636 ca.pem` is a pretend directory
(`sentinel_simdevice::directory`): domain controller `localhost:3636`, account
`svc-sentinel@example.org` with `look-only`, and people such as `jrivera` with
`jrivera-password`.

## Not here yet

- **A test against a real domain.** To confirm there: the error numbers in a refused bind
  (`sub_error`), how long the nested search takes in a large domain, and that `onprem_sid`
  arrives.
- Several domains in one forest: only the domain of the server that answers is looked at.
- Hearing of a change at once instead of within 15 minutes.
