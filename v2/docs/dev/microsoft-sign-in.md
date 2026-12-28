# Sign in with Microsoft (task F1)

OpenID Connect against Microsoft Entra ID, one organization per server.
Code: `crates/sentinel-server/src/microsoft/` (`mod.rs` the trip there and
back, `token.rs` the ID token, `groups.rs` who gets in),
`src/api/microsoft.rs` (endpoints), `crates/sentinel-store/src/microsoft.rs`,
`migrations/0040_microsoft_sign_in.sql`. Web: `auth/microsoft.ts`,
`auth/ConfirmWithMicrosoft.tsx`, `pages/MicrosoftReturn.tsx`,
`settings/Microsoft.tsx`. Tests: `crates/sentinel-server/tests/microsoft.rs`
(against a stand-in for Microsoft with its own key),
`web/e2e/microsoft.changes.spec.ts`. User-facing:
`v2/help/sign-in-with-microsoft.md`.

## The trip

1. `POST /auth/microsoft/{sign-in,confirm,test}` answers with an address at
   Microsoft and sets a cookie that holds state, nonce, the PKCE verifier,
   the purpose and the client id, sealed with the server's key, for 15
   minutes. Nothing is kept on the server.
2. Microsoft sends the browser to `/sign-in/microsoft`, a page of the web
   app. The page posts the code to `POST /auth/microsoft/finish`. A page
   rather than an API address, because our cookies are `SameSite=Strict`:
   they do not come along on the way back from another site, but they do
   with a request the page makes. It also keeps the code out of a `GET`
   that changes something.
3. `finish` compares the state, trades the code for tokens with the client
   secret and the verifier (through `Outbound`: no redirects, 10 s, 64 KiB),
   checks the ID token and does what the purpose says. The purpose comes
   from the cookie, never from the request.

The ID token: RS256 only, signed by a key from the organization's key list
(fetched at each sign-in), `iss` and `tid` of the set tenant, `aud` the
client id, `exp`/`nbf` with a minute of slack, the nonce of this trip.
Access tokens are thrown away; Sentinel asks for nothing but `openid
profile email`.

## Who someone is

`users.external_id` is `tid/oid`. **Never match by name or email**: those
can be changed or given to someone else, and in some tenants a person can
set them (the "nOAuth" mistake). So:

- A user name that already exists refuses the sign-in (`name_taken`).
- An email that another account has is left empty.
- A local account is never turned into a Microsoft one.

## Who gets in

`microsoft_groups` maps an object id to roles and sites. A person's own
object id counts as one of their groups. `groups::admit`:

- in none of them: refused, and an existing account loses its roles,
  sessions and memberships;
- otherwise roles and scope are the union of all their groups (one without
  folders: everywhere). Per-group pairs of role and site are not kept
  apart: roles apply everywhere inside the scope, as for everyone.

`microsoft_group_members` remembers the groups of the last sign-in, so that
changing or removing a group reaches its members at once. Their access
cannot be set by hand (`PUT /users/{id}` answers 422 `role_ids`).

A person in over 200 groups gets no list from Microsoft but a pointer to
Graph (`_claim_names` or `hasgroups`). Sentinel does not follow it, since
that would need rights to read the directory; it says what to change.

The last administrator is counted among **local** accounts only
(`roles::other_admins`), so an outage at Microsoft or an expired secret
cannot lock everyone out.

## Second step

`amr` with `mfa` or `multipleauthn` (or `microsoft.always_second_step`)
counts as the second step. If not, the session is pending like after a
password, and Sentinel's own follows. `amr` and `auth_time` are optional
claims in v2 tokens: the app registration has to ask for them, and a
missing one is never taken as "yes".

Confirming (`RecentMfa`) goes to Microsoft with `prompt=login`;
the answer counts only for the same person, with a second
step, and with `auth_time` in the last 5 minutes. Without `auth_time` it is
refused, since `prompt` is only a wish. The page opens a window and then
asks `GET /auth/mfa` for `recent`: `Cross-Origin-Opener-Policy` cuts the
link between the two windows, so neither can call the other.

## Sessions and tokens

Sessions of `entra` accounts last 12 hours from the sign-in, are not
extended (`touch_session` with no lifetime), and still end with the idle
timeout. API tokens of people who have not signed in for 30 days are
refused (`api_tokens::find`), as nobody tells us when someone leaves.
Passkeys can be the second step but not the only one: a passkey alone would
get in without Microsoft (`PasskeyError::NotLocal`).

## Audit

`auth.microsoft` (success, failure, denied; `detail.reason` such as
`no_group`, `name_taken`, `disabled`), and changes to `microsoft_group`.
Failures count against the address (`accounts.md`).

## Not here yet

- A test against a real tenant. To confirm there: that `amr` and
  `auth_time` arrive once added, and what `amr` holds for each way of
  signing in.
- Other OpenID Connect providers, other clouds than the public one, and
  hearing from Microsoft that someone was removed (SCIM or Graph).
