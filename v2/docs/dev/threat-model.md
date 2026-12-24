# Threat model (phase 1)

Task G3. Sentinel is a tier-0 system: it holds credentials for devices
and, from phase 8, may hold write access to switches. Anyone who takes it
over can watch and later change the network. This page lists what we
protect, who we defend against, where the trust boundaries are, what
defends each one today, and what is left open. Review it at the end of
every phase; a new boundary (agents in phase 5, port actions in phase 8)
gets its own section before it ships.

## What we protect

| Asset | Where it lives | Why it matters |
| --- | --- | --- |
| Secret key (`secrets.key`) | Secrets volume, mode 0600 in a 0700 folder, owned by the server user | Unseals every stored credential (HTTP sign-in passwords, header values, later SNMP/SSH) |
| Sealed secrets | `services.config` and settings, AES-256-GCM with the key above | Device and site credentials |
| Accounts | `users` (Argon2id hashes), TOTP seeds sealed, passkeys, recovery codes hashed | Who can change what |
| Session and API tokens | Only SHA-256 hashes in the database; the token is shown once | A token is the user |
| Push tokens | SHA-256 hash in the database; the token is in the URL | Lets a script report on its own check |
| Audit log | `audit_log`, hash chained | Shows who did what; tampering must show |
| Monitoring data | Metrics, problems, state | Wrong data hides an outage |
| Availability | The server and its database | Sentinel down = nobody is told about outages |

## Who we defend against

1. **Someone on the network with no account** (the default attacker): an
   infected PC on the same VLAN, or anyone reaching the reverse proxy.
2. **A signed-in user going past their role or site scope**: a help desk
   account trying admin actions, or a site-limited user reading another
   site.
3. **A malicious web page in a signed-in admin's browser** (CSRF, clickjacking).
4. **A hostile or compromised monitored device**: answers with huge,
   malformed or script-bearing data (HTTP bodies, DNS answers, cert
   fields, ping replies).
5. **A stolen backup** or a copy of the database without the key.
6. **A compromised dependency** (crate or npm package).

Out of scope for phase 1: a root user on the Sentinel host (they can read
the key; host hardening is the installer's job, see the install guide),
and physical access.

## Trust boundaries and defenses

### Browser and API clients -> server (HTTP)

- TLS ends at the reverse proxy. `SENTINEL_TRUSTED_PROXIES` decides whose
  `X-Forwarded-*` headers count (default loopback only); the client IP in
  logs and the audit trail comes from there (`docs/dev/security.md`).
- Every route but sign-in, setup, password reset, invitation, the
  acknowledge link, passkey
  sign-in, push and `/health` needs a session or API token. Checked by a
  script over every `#[utoipa::path]` handler in G3: each signed-in
  handler calls `require*`, filters by `access.scope`, or only touches
  the caller's own records.
- Roles and site scopes (`access.rs`): permission per action, folder scope
  per host; checks run in the handler before any change and are tested
  in `tests/roles.rs` and friends.
- The acknowledge link in alerts works without a sign-in: whoever reads
  the message can silence the repeats of the problems in it, once, within
  a day. It is signed, can do nothing else, is in the audit log, and the
  others are told that somebody is on it. Set
  `alerts.ack_link_hours` to 0 to have none ([alerts.md](alerts.md)).
- Body limit 1 MiB on the API; JSON only for changes (415 otherwise).

### Sign-in and sessions

- Passwords: 14+ characters, breached-password check (k-anonymity
  range query, fails open with a warning), Argon2id with a small number
  of hashing lanes so a flood queues instead of running the box out of
  memory.
- Lockout per account after repeated wrong passwords (15 minutes).
  Unknown names, wrong passwords and locked accounts take the same time
  and give the same answer (G3 fixed the locked case, which skipped the
  hash and so answered faster).
- MFA is always on for local accounts (TOTP or passkey, recovery codes);
  changes to MFA, tokens and roles need a recent second step (step-up).
- Sign in with Microsoft (`microsoft-sign-in.md`): code flow with PKCE,
  state and nonce sealed in the browser's own cookie; signature, issuer,
  tenant and audience checked; people matched by tenant and object id,
  never by name or email; only listed groups get in; 12-hour sessions; at
  least one local administrator stays.
- Session cookie: random 256-bit token, `HttpOnly; SameSite=Strict`,
  `__Host-` prefix and `Secure` over HTTPS; 30 days sliding, idle timeout
  (`security.session_idle_minutes`, default 8 h); sign-out everywhere and
  per-session sign-out. Password reset ends every session.
- Setup code: printed in the server log only, hashed at rest, five wrong
  tries replace it; setup closes once the first admin exists.

### CSRF and browser hardening

- No CORS. Changes need a same-origin `Origin` (or `Sec-Fetch-Site`), and
  a JSON body, on top of `SameSite=Strict`.
- CSP without `unsafe-inline`, `X-Frame-Options: DENY`, `nosniff`, COOP
  and CORP, HSTS over HTTPS, `no-store` on the API.
- The UI never renders device data as HTML: React escapes text, Help is
  built from our own Markdown at build time.

### Server -> monitored devices (probes)

- Device answers are untrusted input: HTTP bodies read up to 1 MiB, DNS
  answers capped, every text shown is escaped, nothing from a device is
  run, and expressions (triggers, rules) are parsed by our own parser with
  no code execution.
- No external processes: ping, traceroute, DNS and HTTP are done in Rust
  (no `Command::new` in the workspace), so there is no shell injection.
- Certificate checking is on by default; turning it off is per check and
  shown on the check.
- Probing internal addresses is the product's job, so SSRF in the usual
  sense is accepted: who may add or change checks is limited by role, and
  every change is audited.

### Push URLs (scripts -> server)

- The URL token is the credential: 32 random bytes, stored hashed,
  rate limited per check and per client for unknown tokens.
- G3: the request log now writes push paths as `/api/v2/push/…` so the
  token does not end up in Sentinel's logs. Reverse proxies log full
  paths too; the push Help article says to keep proxy logs as private as
  the URLs.

### Service desk (Zoho Desk -> server, P2-D13)

- The sign-in (client secret and refresh token) is sealed for `desk:zoho`;
  the API shows only the client ID. Setting it up needs `settings.manage`
  and MFA again, and is in the audit log without the secrets.
- Nothing listens for Zoho: Sentinel asks. So there is no address to
  attack, and no signature to check.
- Comments and names from Zoho are untrusted: tags are stripped, control
  characters dropped, lengths capped, and they are shown as text with
  "(Zoho Desk)" after the name, so nobody can pass for a Sentinel account.
- What devices say is escaped before it goes into a ticket.
- Someone at the desk can say what fixed a problem and close its ticket.
  They cannot acknowledge or close the problem.
- The desk's agents see the hosts, addresses and comments of every problem
  with a ticket, whatever their access in Sentinel.

### Secrets at rest and backups

- The key file sits outside the database; a database dump alone does not
  reveal credentials. The server refuses to start with a different key
  than the one the database was sealed with.
- The install guide backs up the key and the database separately and
  says to store the key somewhere else.

### Supply chain and build

- `cargo deny` (licenses, sources, duplicates) and `cargo audit` in CI;
  `npm audit` in CI (G3): any advisory in a package the browser loads
  fails the build, and high or critical in the build tools.
- `unsafe_code = "forbid"` across the workspace; `Cargo.lock` and
  `package-lock.json` committed; builds use `--locked` / `npm ci`.
- The image is distroless (no shell), runs as user 65532 with a
  read-only root, no capabilities and `no-new-privileges`; base images
  pinned by tag.

## G3 review results

| # | Finding | Severity | Status |
| --- | --- | --- | --- |
| 1 | Push tokens written to the request log (path) | Medium | Fixed: path redacted, unit test |
| 2 | Locked accounts answered sign-in faster than wrong passwords (tells an attacker a name exists) | Low | Fixed: dummy hash on the locked path |
| 3 | `npm audit`: Vite 5 and Vitest 3 had advisories (dev server path traversal, Vitest RCE gadgets) | Moderate, dev only | Fixed: Vite 8, Vitest 5, plugin-react 6; 0 advisories |
| 4 | No per-address limit on sign-in: one address can try many accounts (password spraying) | Low (14+ char passwords, breach check, MFA always) | Fixed in phase 2 (P2-A1): 30 failures in 10 minutes per address, then 429 (`accounts.md`) |
| 5 | A flood of sign-ins queues behind the hashing lanes and slows real sign-ins | Low | Fixed with 4: refused before any hashing |
| 6 | Root on the host can read the secret key | Accepted | Documented; a hardware or OS keystore is a "Later" idea |
| 7 | Sessions last 30 days sliding | Accepted | Idle timeout (8 h default) bounds it; admins can shorten it |
| 8 | A right password cleared the count of wrong second steps, so someone who knew the password could try codes without end | Medium | Fixed in phase 2 (P2-F1): only a right second step clears it, with a test |

Checked and found sound: auth on every route, permission and scope
checks, cookie flags, CSRF layer, CSP, token storage (hashes only, shown
once), token randomness (OS RNG), key file permissions, no process
spawning, probe input limits, audit chain.

## Before each later phase

- Phase 2 (problems, notifications, Entra sign-in): per-address sign-in
  limiter and OIDC state/nonce/PKCE (done); notification channels hold secrets
  (seal them); outbound webhooks must not follow redirects to other hosts.
- Phase 3-4 (SNMP, network): SNMP communities and v3 keys sealed;
  trap/syslog listeners are unauthenticated UDP: rate limit and size cap.
- Phase 5 (agents): mTLS, enrollment tokens, revoke, agent data untrusted.
- Phase 8 (port actions): off by default, separate write credentials,
  fixed command templates, MFA step-up, kill switch, full audit.
- Before production: an outside penetration test.
