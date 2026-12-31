# Phase 1 build plan: core model

Status: ready to start (written 2026-12-10). Source of truth for scope is
`v2/docs/plan.md` (phase 1 row) and the phase 1 rows of
`v2/docs/feature-list.md`. Page designs are in `v2/docs/mockups/phase-1/`.

**Exit criteria (from the plan):** 300 hosts with 20,000 synthetic services
run with poll lag under 10 seconds, and the state engine passes a named test
for each of issues #23 to #35. The 72 hours this first asked for were dropped
(owner, 2026-12-30; see [load-test.md](../dev/load-test.md#still-to-do-the-three-day-watch)). Plus, as for every phase: every
phase 1 page has its Help article, and the owner signs off a sandbox deploy.

## How to work this plan (any account, any session)

1. Read `v2/CLAUDE.md`, then this file.
2. Pick the first task whose status is `todo` and whose "Needs" are all
   `done`. Check the open PRs into `main` first: a PR titled `P1-XX ...` means
   someone already has it.
3. Branch from `main` as `p1/<task-id>-<short-name>` (e.g. `p1/a1-database`).
   Open a draft PR into `main` titled `P1-XX: <task name>` early, so others see it.
4. Do the task, including its tests and its Help article or dev notes.
   CI must be green.
5. In the same PR, set the task's status below to `done` and add one line
   under "Notes for later tasks" if you learned something the next session
   needs (a crate quirk, a changed decision, a gotcha).
6. Ask the owner before merging. One task per PR; split a task if its PR
   would be over roughly 1,500 changed lines (tests and fixtures excluded).

Statuses: `todo`, `in progress (PR #n)`, `done`, `dropped (reason)`.

## Decisions for this phase

These fill gaps the plan leaves open. Change them here, in a PR, if they turn
out wrong.

- **Crates, not 15 of them yet.** Phase 1 adds three library crates next to
  the existing ones: `sentinel-state` (pure state engine, no I/O),
  `sentinel-store` (sqlx, migrations, queries) and `sentinel-probes` (network
  checks). API, scheduler, ingest and auth live as modules inside
  `sentinel-server` until one grows enough to earn its own crate.
- **Database access:** `sqlx` (postgres, tokio, rustls, migrate) with
  compile-time checked queries in offline mode (`.sqlx/` committed) so CI
  builds without a database. Migrations in `v2/migrations/NNNN_name.sql`,
  run at startup before the server listens (#62).
- **Minimal problems in phase 1.** The plan puts the problem manager and its
  UI in phase 2, but issues #23, #24, #30 and #34 are about opening and
  closing problems. Phase 1 therefore ships the `problems` table with
  open/close and the one-open-problem-per-key rule, driven by the state
  engine, with no alerting and no Problems page. Phase 2 builds on it.
- **Agent stays in phase 5.** A few agent rows in the feature list are tagged
  phase 1; the plan's phase table puts the agent in phase 5, and that wins.
  Phase 1 includes the "agent heartbeat" host check mode as a type only.
- **Trigger expressions** (Must, phase 1) ship as a small expression language
  with the functions listed in the feature list, parsed and evaluated in
  `sentinel-state`. The expression tester (last 7 days) needs the metrics
  store, so it is its own task (D9).
- **Breached-password check** uses the k-anonymity range API (only the first
  5 characters of the SHA-1 hash leave the server). If the server has no
  internet access the check is skipped with a visible notice, and an admin
  can load an offline list. Homelabs without internet still work.
- **Email in phase 1** is only what invitations and password reset need: one
  SMTP setting and a plain sender. Alert channels are phase 2.
- **Lockout numbers** match v1's phase 0 fix: 10 failed passwords or 5 failed
  MFA codes lock the account for 15 minutes.

## Tasks

### A. Foundation

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| A1 | Database: `sentinel-store` crate, sqlx pool, migration runner, first migration (settings, config_changes, audit_log); `v2/scripts/test-db.sh` running a throwaway TimescaleDB container; CI job with a TimescaleDB service | none | done |
| A2 | Settings and secrets: settings table with "env seeds once, stored value wins"; `SECRETS_DIR` key file generated on first start (mode 0600), AES-GCM helper for secrets at rest, never logged; config from env with clear startup errors | A1 | done |
| A3 | API skeleton: `/api/v2` router, one error shape `{error:{code,message,fields?}}`, request ids, tracing, OpenAPI via utoipa, `/api/v2/openapi.json`, server serves the built web UI | A1 | done |
| A4 | Audit log and config changes: append-only `audit_log` with hash chain (tamper-evident), `config_changes` with before/after JSON diff; one helper every write path calls; test that a broken chain is detected | A1 | done |
| A5 | Security headers and CSRF: Origin check on every mutation, JSON-only mutations, CSP, HSTS when HTTPS, `X-Content-Type-Options`, frame denial; trusted-proxy setting for client IPs (only listed proxies, as in the v1 fix) | A3 | done |

### B. Accounts and sign-in

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| B1 | Local accounts: users table, Argon2id, 14+ characters, breached-password check, lockout, `token_version` for revocation | A2, A4 | done |
| B2 | Sessions: HttpOnly Secure SameSite cookie, 30-day sliding, revoked on role change, delete, password change (#15); "sign out everywhere"; idle timeout setting | B1, A5 | done |
| B3 | MFA: TOTP with replay protection and recovery codes; MFA always on for local accounts; step-up helper ("ask for MFA again before this action") for later write features | B2 | done |
| B4 | Passkeys (WebAuthn, any FIDO2 authenticator such as Windows Hello or a phone; never require a hardware key) as sign-in and as MFA | B3 | done |
| B5 | First-run setup: `/setup` only while no admin exists; step 1 local admin (password + authenticator or passkey, recovery codes), steps 2 to 4 (server basics, first devices, alerts) skippable; never asks for Active Directory | B3, C2 | done |
| B6 | Roles and site scopes: Admin, Operator, Viewer, custom roles from permissions; scope by site or folder enforced in every query (one helper, tested with a user who must not see another site) | B2, C1 | done |
| B7 | Invitations and password reset: atomic invite (#19), one-use expiring links, reset for local accounts (#81), SMTP setting | B1, A2 | done |
| B8 | API tokens: per user, scopes (read, write, admin), expiry, last used, never more than the owner can do; shown once, stored hashed (#71) | B6 | done |
| B9 | Role grants: permissions everywhere or on host groups, several roles per person, new `devices.configure` and `servers.act` (owner request: network vs systems administrators); reads stay global | B6, C4 | done |

### C. Inventory

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| C1 | Folders and sites: unlimited-depth tree, move hosts and folders, site flag with address, coordinates, time zone, networks, notes; inherited settings resolver (host override > rule > folder nearest first > profile default > global) returning the value and where it came from | A4 | done |
| C2 | Hosts: one host model, check mode (ICMP default, agent heartbeat, TCP port, none), multiple addresses and DNS name, notes (Markdown, sanitized) and links, enable, disable and pause (pause closes open problems, #30) | C1 | done |
| C3 | Tags and labels: tag groups, the 7 built-in starter groups (Role, Criticality, Environment, Site, Category, Owner team, Patch group) with auto-fill where detectable and a "Needs a look" list; free `key:value` labels | C2 | done |
| C4 | Host groups: named groups by folder, tag, label or hand-picked, for permissions and reports | C3 | done |
| C5 | Rules ("Thresholds and settings"): rule sets by topic, match conditions (folder with or without subfolders, tags, labels, host and service name regex, host group), first-match or merge evaluation, disabled and expiring rules, "Rule explain" on any host or service; `web.link` setting for the device web page link (owner request) | C3, C4 | done |
| C6 | Bulk edit with preview (folder, tags, credentials) and Clone host | C5 | done |

### D. Monitoring engine

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| D1 | State engine (`sentinel-state`, pure): service states OK/WARNING/CRITICAL/UNKNOWN/PENDING, host UP/DOWN/UNREACHABLE, soft and hard with `max_attempts` and `retry_interval`, thresholds (upper, lower, absolute, percent, rate, "for N minutes"), recovery thresholds, severity mapping, flapping (30 % over 21 checks), stale (3 × interval), human check output; table tests including the #23 to #35 cases below | none | done |
| D2 | Metrics store: `series` and the `metrics` hypertable, compression after 2 days, continuous aggregates 5 m, 1 h, 1 d (`WITH NO DATA`), retention policies on every hypertable (#26, #36, #43), text values | A1 | done |
| D3 | Ingest pipeline: bounded channel, batches by COPY (at most 1 s or 5,000 rows), latest value per series in memory, back-pressure metrics; problems table with open/close and a partial unique index for one open problem per (host, service, trigger) (#24) | D1, D2 | done |
| D4 | Scheduler: per-service interval with jitter, per-protocol concurrency limits (ICMP 64, HTTP 128, tunable), no missed-tick pile-ups (#25), live config (a change reaches the scheduler within 5 s), Check now, poll-lag metric | D3, C5 | done |
| D5 | Probes 1: ICMP (loss, RTT min/avg/max, jitter; unprivileged socket or CAP_NET_RAW with a clear error) and TCP (connect time, optional send/expect and TLS) | D4 | done |
| D5b | Service API (split from D4/D5): list, add, edit (rename keeps history), pause/disable (closes problems, #30), remove; params checked by the probe; permission per host; change history | D5 | done |
| D6 | Probes 2: HTTP(S) (method, headers, body, auth, status ranges, keyword present or absent, JSON path, response-time WARN/CRIT, redirects, client certs, #75) and TLS certificate (days left, chain, hostname, weak protocol flags). Split into D6a, D6b, D6c | D5 | done (as D6a, D6b, D6c) |
| D6a | Website (HTTP) checks: method, headers, body, status ranges, keyword present or absent, JSON path, response-time WARN/CRIT, redirects | D5b | done |
| D6b | TLS certificate check: days left, chain, hostname, weak key or signature, protocol | D6a | done |
| D6c | Sign-in for website checks (basic, bearer, client certificate) with sealed secret params, never returned by the API | D6a | done |
| D7 | Probes 3: DNS (A, AAAA, CNAME, MX, TXT, NS, SOA, PTR, SRV; expected values; resolver choice; SOA serial drift) and domain expiry (RDAP with WHOIS fallback, at least 12 h interval, failure = UNKNOWN never CRIT) | D5 | done (split into D7a, D7b) |
| D7a | DNS checks: A, AAAA, CNAME, MX, TXT, NS, SOA, PTR, SRV; expected values (or exactly these); chosen server; SOA serial on every name server | D5 | done |
| D7b | Domain expiry: RDAP with WHOIS fallback, at least 12 h interval, failure = UNKNOWN never CRIT | D7a | done |
| D8 | Push and heartbeat: unique URL per service, down after interval + grace, ping carries status, message and value (#74); rate limited, token in the URL hashed at rest | D4, A5 | done |
| D9 | Trigger expressions and the expression tester: `last`, `avg`, `min`, `max`, `sum`, `count`, `change`, `diff`, `nodata`, `percentile`, `trendline`, and/or across metrics; tester replays the last 7 days and shows when it would have fired | D2, D1 | done (split into D9a, D9b, D9c) |
| D9a | Trigger expression language: parser with error positions, evaluator over supplied samples (all functions above, three-valued and/or), per-call values for explanations | D1 | done |
| D9b | Triggers stored per host or service (expression, recovery expression, severity), evaluated every 30 s, problems keyed by trigger, API with live validation | D9a, D3 | done |
| D9c | Expression tester: replay the last 7 days from the metrics store, show when it would have fired and cleared | D9b, D2 | done |
| D10 | Self-monitoring: Sentinel is a host with services (poll lag, ingest rate, queue depth, DB size and growth, cache hit) feeding the System health page | D4 | done |

### E. Web UI

Each page task includes its "?" link and Help article (task F1 must be done
first), server-side paging where it has a table, loading, empty and error
states, and a Playwright smoke test against the seeded demo database (E1).

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| E1 | App shell: sidebar (all groups open, scrolls on its own), top bar, routing, theme switch (dark default, light, follow computer, per user), 404 page, error and loading patterns, unsaved-change guard (in-page, no `window.confirm`), one time zone setting with UTC on hover; seeded demo database for tests and screenshots | A3 | done |
| E2 | Data plumbing: server-side tables (paging, sort, filter, columns; #51), filters in the URL, saved views, one SSE stream per tab that updates rows in place and pauses in hidden tabs (#57), state badges (icon + word + color), hover mini-graphs (one shared component) | E1, D2 | done |
| E3 | Sign in, First-run setup, Your profile (password, MFA, passkeys, theme, time zone, preferences) | B4, B5, E1 | done (as E3a, E3b) |
| E3a | Sign in (password, second step, passkey), First-run setup, invitation, forgotten and forced password pages | E1, F1 | done |
| E3b | Your profile, with preferences kept on the server | E3a | done |
| E4 | Hosts page (fills the page height) and Services page; the address is the device web page link (`web_link`, new tab, `rel="noopener noreferrer"`) | E2, C3 | done |
| E5 | Host detail (Overview, Services, History, Settings tabs for phase 1; others appear with their phases) with Check now and host quick actions (ping, traceroute, SSH/RDP links, device web page from `web_link`), Rule explain | E4, D5 | done |
| E6 | Service detail: state, thresholds and where each came from (Rule explain), graph, state history, check output | E5, D9 | done (as E6a, E6b) |
| E6a | Service page (`/services/:id`): last result, graphs, thresholds and their source, state changes; the form that adds and changes a service of any kind | E5, D9 | done |
| E6b | Triggers on the host's page: list, add and change with live checking, test on past data | E6a | done |
| E7 | Add device, phase 1 version: address, host check mode, pick checks from the probes above, save. SNMP detection and "Add several" arrive in phases 3 and 4 | E5 | done |
| E8 | Folders and sites, Thresholds and settings, Tags and labels pages | C5, C6, E2 | done (as E8a, E8b, E8c) |
| E8a | Folders and sites page | C5, E2 | done |
| E8b | Thresholds and settings page | E8a | done |
| E8c | Tags and labels page | E8a | done |
| E9 | Admin pages: Users and roles (local users; AD section hidden until AD is set up), Authentication (local account rules, MFA policy, passkeys), API tokens, Audit log, System health, Settings (one page, no tabs) | B8, A4, D10, E2 | done |
| E9a | Users and roles page, first passwords, resets, turning accounts off | B8, E8c | done |
| E9b | Settings API, Authentication and Settings pages | E9a | done |
| E9c | API tokens and System health pages | E9a, D10 | done |
| E9d | Audit log API and page | E9a | done |
| E10 | Global search (`/` shortcut) over hosts, services, addresses, folders and pages; Getting started checklist on the home page; context links and breadcrumbs everywhere | E4 | done |

### F. Help and docs

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| F1 | Help wiki engine: Markdown articles in `v2/help/`, built into the web app; Help page and article page; "?" side panel; search with typo tolerance; a build check that fails when a page points to a missing article | E1 | done |
| F2 | Developer docs: `v2/docs/dev/` with architecture, data model, state engine rules and "how to add a probe" | D6 | done |

### G. Load test, security review and sign-off

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| G1 | Load test harness: synthetic targets (local HTTP/TCP/ICMP responders and push senders) for 300 hosts and 20,000 services; report poll lag p50/p95/p99, ingest rate, CPU, memory, DB growth | D8, D10 | done (harness and a 20 min full-size run; the 72 h run was dropped by the owner, 2026-12-30) |
| G2 | Sandbox deploy: Docker Compose (server, TimescaleDB), non-root, read-only filesystem, pinned images, HTTPS by DNS name, backups of the secrets volume documented; Help article "Install with Docker Compose" written for a first-time installer (requirements: 64-bit Linux, Docker Engine + Compose plugin, 2 vCPU, 4 GB RAM, 20 GB disk to try it; download, first start, setup code from the logs, first-run setup, behind a reverse proxy, backups, updates, removal), tried end to end on a clean VM; includes a "Proxmox VM" section (create a Debian 12 or Ubuntu 24.04 VM, or an LXC container with nesting and keyctl on for Docker) since the first install is in a Proxmox homelab | all A to F | done in the build sandbox (image, Compose, restore test); the homelab install is the clean-VM run |
| G3 | Phase security review: threat model in `v2/docs/dev/threat-model.md`, `cargo audit`, `cargo deny`, `npm audit` in CI, review of auth, sessions, CSRF, scopes and secrets; findings fixed or recorded | G2 | done (threat model, npm audit in CI, 3 fixes, 2 items for phase 2) |
| G4 | Owner sign-off: walk through every phase 1 page in the sandbox; update `v2/CLAUDE.md` "Phases" line | G3 | todo |

## Issues #23 to #35 as named tests

Each becomes a named test, mostly in `sentinel-state` (D1) or the problem
store (D3). Some describe v1 features that arrive in later phases; their
test is written in that phase, and listed here so it isn't forgotten.

| Issue | What must hold in v2 | Test lives in | Phase |
| --- | --- | --- | --- |
| #23 | A state change during downtime is still recorded; when downtime ends, the problem state matches the real state (no stuck "down" or missed recovery) | D1 | 1 (downtime objects themselves arrive in 2; the engine takes a "suppressed" flag now) |
| #24 | Only one open problem per (host, service, trigger); a second open attempt updates the count instead | D3 | 1 |
| #25 | Each service runs on its own interval; checks run concurrently; a slow check doesn't delay others; no tick pile-up | D4 | 1 |
| #26 | Every hypertable and growing table has a retention policy; a test lists tables without one and fails | D2 | 1 |
| #27 | Certificate and domain expiry warnings re-arm after a renewal | D1, D6 | 1 |
| #28 | After a restore, every in-memory cache (scheduler, rules, channels, report schedules) reloads | backups task | 4 |
| #29 | Editing a service can set any field back to "inherit" or empty; saving never changes enabled or paused | C2 | 1 |
| #30 | Pausing a host or service closes its open problems with a note, and paused time is excluded from availability | C2, D3 | 1 |
| #31 | Agent offline and recovery: exactly one problem and one recovery, no false offline after a late heartbeat | D1 (heartbeat as a service) | 1, again in 5 |
| #32 | Report scheduler reloads without races and starts even if the first load fails | reports task | 8 |
| #33 | Saving config never overwrites state written by the engine (state lives in its own table, never in the config row) | C2, D3 | 1 |
| #34 | Agent problems are problems like any other (they appear wherever problems do) | D3 | 1, again in 5 |
| #35 | Every notification, including expiry warnings, is in the delivery log; a retry sends the original message, not the current state | alerting task | 2 |

## Page designs for this phase

Full-page renders of the locked mockups, with sample names. Build to these;
where a design and the feature list disagree, ask the owner.

| Page | Design |
| --- | --- |
| Sign in | [login.png](../mockups/phase-1/login.png) |
| First-run setup | [setup.png](../mockups/phase-1/setup.png) |
| Hosts | [hosts.png](../mockups/phase-1/hosts.png) |
| Host detail | [host-detail.png](../mockups/phase-1/host-detail.png) (phase 1 shows only its own tabs) |
| Service detail | [service-detail.png](../mockups/phase-1/service-detail.png) |
| Services | [services.png](../mockups/phase-1/services.png) |
| Add device | [add-device.png](../mockups/phase-1/add-device.png) (phase 1 version: no SNMP detection yet; since then it asks what to monitor first, see the E7b note) |
| Folders and sites | [folders.png](../mockups/phase-1/folders.png) |
| Thresholds and settings | [rules.png](../mockups/phase-1/rules.png) |
| Tags and labels | [tags.png](../mockups/phase-1/tags.png) |
| Users and roles | [users.png](../mockups/phase-1/users.png) |
| Authentication | [auth.png](../mockups/phase-1/auth.png) |
| API tokens | [tokens.png](../mockups/phase-1/tokens.png) |
| Audit log | [audit.png](../mockups/phase-1/audit.png) |
| System health | [system.png](../mockups/phase-1/system.png) |
| Settings | [settings.png](../mockups/phase-1/settings.png) |
| Your profile | [profile.png](../mockups/phase-1/profile.png) |
| Help wiki | [help.png](../mockups/phase-1/help.png) |
| Help article | [help-article.png](../mockups/phase-1/help-article.png) |

The mockups show features from later phases (Problems counts, Interfaces tab,
AD users, Rackpath links). Leave those out until their phase, without leaving
holes in the layout.

## Should and Could items (after the Musts, if time allows)

Mail, SSH, LDAP and NTP checks; command palette (`Ctrl K`); table density;
rule search; experimental features switch; LibreNMS device definitions
license check (needed before phase 3).

## Notes for later tasks

(Add one line per lesson, newest last.)

- A1: the workspace `rust-version` is the newest stable Rust (1.100 as of this task; sqlx 0.9 alone needs 1.94). The toolchain file tracks `stable`; raise `rust-version` when a newer feature is needed. Dynamic SQL strings must be wrapped in `sqlx::AssertSqlSafe` (only for text the code built itself).
- A1: the server needs `SENTINEL_DATABASE_URL` and migrates before listening. Database tests use `TestDb` (own database per test) and skip without `SENTINEL_TEST_DATABASE_URL`; CI and `scripts/test-db.sh` set `SENTINEL_TEST_REQUIRE_DB=1` so they cannot silently skip.
- A1: after changing a `query!` macro or a migration a query uses, run `./scripts/test-db.sh --prepare` and commit `.sqlx/`; CI's `sqlx` job checks it. Tables a query macro reads must exist when preparing (sqlx's own `_sqlx_migrations` is read with plain `query`).
- A1: `audit_log` is already append-only (trigger refuses UPDATE, DELETE, TRUNCATE) and has `prev_hash`/`hash` (32 bytes each); A4 only writes and verifies the chain. `config_changes` has a CHECK tying `action` to `before`/`after`. Both, like `settings`, record the actor as a snapshot (`actor_kind`, `actor_id`, `actor_name`), not a foreign key. Both are kept forever, so D2's "#26 retention" test must allow-list them.
- A1: the TimescaleDB image restarts once after initdb; a server can connect to the temporary instance on the very first boot. G2's Compose file should start the server only after the database's healthcheck passes twice or use a `depends_on` healthcheck with a start period.
- A1: an admin how-to is in `v2/help/database.md` (plain Markdown, no front matter); F1 should pick it up when it builds the Help wiki.
- A2: config lives in `sentinel-server/src/config.rs` (all env errors reported together; `_FILE` variants for secrets); settings in `settings.rs` with a `REGISTRY` of `SettingDef`s, and a test fails if one is missing from `help/configuration.md`. Read settings per use with `Settings::get`; secret settings only via `get_secret`/`set_secret`. Dev notes: `docs/dev/configuration.md`.
- A2: seal secrets with `KeyRing::seal_str(context, ..)` where `context` is the stable identity of the field (`credential:<id>:password`), never an editable name. The DB stores the key fingerprint as `secrets.key_id`; a different key refuses to start.
- A2: `smtp.*` settings (host, port 587, username, password (secret), from) are already registered for B7, seeded by `SENTINEL_SMTP_*`. `Settings::set` does not yet write the audit log or `config_changes`; A4 should wrap it.
- A2: for G2, the secrets folder (`/var/lib/sentinel/secrets`, or `SENTINEL_SECRET_KEY`) must be a persistent volume backed up separately from the database; a lost volume is caught at start by the key check.
- A2: use `sentinel_store::testing::TestDb::migrated()` for database tests in any crate.
- A3: API conventions are in `docs/dev/api.md`: handlers return `Result<Json<T>, ApiError>`, bodies via `ApiJson<T>` (JSON only), every handler gets `#[utoipa::path]` and goes in `ApiDoc` `paths(...)` (a test fails if a documented path is not routed). Error bodies also carry `request_id`. Router tests need no database (`tests/api.rs` builds `AppState` on a lazy pool to a closed port).
- A3: utoipa 6 and tower-http 0.7 (only its `fs` feature). Request ids and request logging are our own middleware (`api/request.rs`), not tower-http's, so incoming ids are validated. `/health` stays the database-free liveness check; `/api/v2/health` pings the database.
- A3: the server serves the built UI from `SENTINEL_WEB_DIR` (default `/usr/share/sentinel/web`); G2's image must copy `web/dist` there. A5 adds security headers on top of `api::app`.
- A4: every configuration write calls `sentinel_store::audit::record_change` on the transaction that makes the change (lock the "before" row with `FOR UPDATE`); other events use `audit(..)` with an `Outcome`, failures and denials included. `Settings::write` is the reference write path. Notes: `docs/dev/audit-log.md`.
- A4: the hash chain is built by a database trigger (migration 0002), ordered by `chain_seq`; clients cannot set `at`, hashes or the sequence. If a column is added to `audit_log`, extend `audit_log_canonical` in a new migration and bump its `v`. `sentinel-server verify-audit-log` checks the chain.
- A4: `Settings::set`, `set_secret` and `reset` now take `(&Actor, &Origin)`; B-tasks build the `Actor` from the session and the `Origin` from the request (A5 supplies the client IP).
- A5: every request has `Extension<ClientInfo>` (client IP after trusted-proxy handling, https, host); build the audit `Origin` with `client.audit_origin()`. All mutations pass `csrf_layer` (Origin or Sec-Fetch-Site check, JSON-only bodies); API scripts without `Origin` pass, so tokens (B8) must still be checked. CSP has no `'unsafe-inline'`. The Vite dev proxy must keep `Host`. Notes: `docs/dev/security.md`.
- B1: `sentinel_server::accounts::Accounts` owns local accounts: `create_local`, `check_password` (lockout, audited; returns `Ok/Failed/Locked/Disabled`; B2 shows one message for Failed and Locked), `set_password` (rules, last-5 history, bumps `token_version`). `users.failed_mfa` is ready for B3. No roles yet (B6). sqlx has no time crate feature yet: lock times are computed in SQL; add `time` when a task needs timestamps in Rust. Notes: `docs/dev/accounts.md`.
- B2: protected handlers take `CurrentUser` (401 without a session, 403 `password_change_required`). Sessions are revoked by bumping `users.token_version` (B6 must bump it on role changes) or disabling the user. Sign-in is one step for now; B3 adds an MFA-pending session state (see `docs/dev/sessions.md`). The idle timeout setting is read per request.
- Since 2026-12-29 (owner) the second step is asked for at sign-in only: `RecentMfa`, `require_recent_mfa` and `useStepUp()`, which the notes below name, are gone. See "Asked once" in `docs/dev/mfa.md`.
- B3: sign-in is two steps (pending session, then `/auth/mfa/verify`; see `docs/dev/mfa.md`). Write features that need "MFA again" take the `RecentMfa` extractor (5 minutes). B4 adds passkeys as another `SecondStep`/setup option; admin reset of a lost authenticator belongs with user management (help has a SQL stopgap). B5's first-run setup must create the admin and enroll the authenticator in one flow.
- B4: passkeys (webauthn-rs) are a second step, a step-up and a passwordless sign-in; endpoints in `api/passkeys.rs`, notes in `docs/dev/passkeys.md`. They need `general.external_url` or a host name over HTTPS (409 otherwise), so B5's setup should offer the passkey option only when `POST /auth/passkeys/register/start` succeeds and fall back to the authenticator app. At sign-in an account gets exactly one first second step (app or passkey); adding the other comes later from the profile (E3) and needs `RecentMfa`. `MfaStatus` now has `passkeys`. E3's sign-in page needs `navigator.credentials` with base64url JSON (WebAuthn `toJSON`/`parse*OptionsFromJSON`).
- B7: `Accounts::invite` / `revoke_invitation` exist but have no endpoint yet: B6 adds the admin endpoints (and stores the invited role on `invitations`). Links need `general.external_url` (never built from `Host`). Email goes through `crate::mail::Mailer` (`smtp.*` read per send, new `smtp.security` setting; `Mailer::capture()` for tests); phase 2 alert email can reuse it. New choice-type settings use `Kind::Choice`. Notes: `docs/dev/invitations.md`.
- C1: folders are `folders` (root "All hosts" is id 1, `sentinel_store::folders::ROOT`); sites are folders with `is_site`, never nested, so a folder has at most one site (`FolderView.site_id`, for B6 scoping). Moving hosts arrives with C2: give `hosts.folder_id` `ON DELETE RESTRICT` and make `Folders::delete` refuse folders with hosts. The resolver (`folders::resolve::resolve`) takes all five layers; C2 fills the host layer, C5 rules, phase 3 profiles. Inherited setting keys live in `resolve::INHERITED`. Folder endpoints take `CurrentUser` only; B6 adds permissions and site scope. Notes: `docs/dev/folders.md`.
- C2: hosts are `hosts` (`sentinel_store::hosts`, service `crate::hosts::Hosts`). Pausing does not close problems yet: D3 must close the host's open problems in `Hosts::set_state`'s transaction; paused periods are in `host_pauses` for availability (#30). D4/D5 read `check_mode`, `check_port`, `check_target` and skip disabled and paused hosts. Notes render through `crate::markdown::render` (sanitized; `notes_html` on hosts and folders). The host list is not paged yet. Notes: `docs/dev/hosts.md`.
- B5: first-run setup needs a setup code from the server log (`sentinel-server setup-code` prints a fresh one) so the first visitor cannot claim a new server; state in `first_run`. B6 must give `first_run.admin_user_id` the Admin role. `/setup/basics` and `/setup/finish` are for that admin only, after the second step. New setting `general.server_name`. Steps 3 and 4 have no endpoints of their own yet (hosts API now; scans in phase 4, alert channels in phase 2). E-tasks build the page from `GET /api/v2/setup`. Notes: `docs/dev/first-run-setup.md`.
- B6: handlers take `api::auth::Caller` (`require(Permission)`, `require_recent_mfa`); every service method on scoped things takes `&Scope` and answers out-of-scope as not found. Later scoped features (problems, maps, reports) must do the same. Roles are `roles` (1 Administrator, 2 Operator, 3 Viewer; new accounts are Viewers); there is no `is_admin` column. B8 tokens must never exceed the owner's current access (`Access::load` per request). B6 is split: part 1 (model and enforcement) and part 2 (endpoints to manage roles, users' access and invitations). Notes: `docs/dev/roles.md`.
- B6 part 2: users, roles and invitations are managed under `/api/v2/users`, `/roles` and `/permissions` (`crate::roles::Roles`); E9 builds the Users and roles page from them. Grant rules: a non-admin `users.manage` holder never grants more than they have (permissions or sites), never touches an administrator, and the last administrator is kept. Changes need a recent second step.
- B8: handlers that take `Caller` accept `Authorization: Bearer sntl_...` as well as the session; `Caller.via` says which, `Caller.user` is the owner. Account endpoints (`SignedIn`/`CurrentUser`) stay session-only. Tokens never pass `require_recent_mfa`, so step-up actions need a person. The tokens page (E9) builds on `/api/v2/tokens`. Notes: `docs/dev/api-tokens.md`.
- C3 part 1: tags are `tag_groups`/`tag_choices` with host and folder tags (`crate::tags`). Match tags by the choice's `built_in` key, never its name. A host's tag resolves host → folder → auto → default; Site is the site folder, never stored. Call `tags::autofill` in the same transaction after anything that changes a host's name, folder or tags; detection (phases 3, 5) sets Role as `auto` or calls `tags::suggest`. C4/C5 match on resolved tags. Part 2 adds editing groups (shipped values are in the `shipped_*` columns for reset) and labels. Notes: `docs/dev/tags.md`.
- C3 part 2: group editing (`Tags::create_group` and others; reset is SQL from the `shipped_*` columns; names may not start with `~`) and host labels (`host_labels`, `crate::labels`). Detection sets labels with `sentinel_store::labels::set_auto`; known automatic keys are in `labels::AUTOMATIC`. C4/C5 match labels by key and value.
- C4: host groups (`crate::host_groups`). Membership is computed when asked (`HostGroups::membership` gives group id to host ids, unscoped) from resolved tags (`tags::resolved`), folders and labels. Same thing ORed, different things ANDed. Folders, tag groups and choices used by a group cannot be deleted (409). User scopes are still folders only; host groups do not limit access yet (see `docs/dev/host-groups.md`). C5 rules match a host group with `membership`. Notes: `docs/dev/host-groups.md`.
- B9: roles are lists of grants (everywhere or on host groups) and users have several roles (`user_roles`). Host changes check `Caller::require_on_host` (or `require_on_hosts`); changes reaching many hosts (folders, folder tags, host groups) use `require_everywhere`. Later write features (phase 2 problem actions, phase 3 device commands with `devices.configure`, phase 5 server actions with `servers.act`) must check per host the same way. Seeing is never a grant. Notes: `docs/dev/roles.md`.
- C5: rules are `crate::rules` (rule sets in code, `RULE_SETS`; each inherited setting in exactly one set). Resolve host settings with `rules::Evaluator` (load once, then `settings`/`value`/`explain`); D4's scheduler should hold one and rebuild it when rules, folders, tags, labels, host groups or hosts change. Service name patterns are not in yet: add them with the first service rule set. New setting `web.link` and `HostView.web_link` (device web page, opened outside Sentinel); phase 3 should hide it for devices with no web port. Notes: `docs/dev/rules.md`.
- C6: bulk edit is `crate::bulk` (`POST /hosts/bulk/preview` and `/apply`): folder, tags, labels and setting overrides. Preview and apply run the same code; preview rolls back, apply refuses with 409 when the `preview_id` (hash of the edit and the per-host diffs) no longer matches. E8/E4's Bulk edit dialog shows `hosts[].changes`. Credentials do not exist yet (phase 3): add them as a change kind then. Clone host is `POST /hosts/{id}/clone` (copies overrides, manual tags and labels; not addresses or state). Notes: `docs/dev/bulk-edit.md`.
- D1: `sentinel-state` is pure (`step`, `stale`, `reset`; `Thresholds::evaluate`). `Status` is serde and goes in its own table (D3); D3 must load `status.problem` from the problems table before each step and feed `stale` verdicts through `step` (they carry `based_on` so a late heartbeat wins, #31). Severity default: CRITICAL/DOWN = High, UNKNOWN = Average, WARNING = Warning. Notes: `docs/dev/state-engine.md`.
- D2: metrics are `series` + the `metrics` hypertable with real-time aggregates `metrics_5m`/`_1h`/`_1d` (`sentinel_store::metrics`: `series`, `insert`, `read`, `latest`). Times are epoch seconds. Retention comes from the `retention.*` settings, applied hourly by `sentinel_server::retention`. Any new table must get a retention policy or purge, or a reason in `NO_RETENTION` (`crates/sentinel-store/tests/metrics.rs`), or that test fails. Notes: `docs/dev/metrics.md`.
- D3: check results go through `crate::ingest::Ingest` (`submit` refuses when full, `submit_wait` waits, `flush` for tests); one worker judges each result with `Judge` (state engine + `problems`/`check_status` tables in one transaction) and writes measured values by `COPY`. Engine settings come from the inherited `check.*` settings via `rules::Evaluator` (cached 5 s). `main.rs` starts it (`_ingest`): D4's scheduler and D8's agent endpoint should take that handle (put it in `AppState` then). `Ingest::stats` is for System health (D10). Stale sweep runs every minute (services UNKNOWN; host checks only for agent hosts). Pausing/disabling closes problems and clears `check_status` in `Hosts::set_state` (#30). Problems have `trigger = ''` for now; triggers come with phase 2. Notes: `docs/dev/ingest.md`.
- D4: the scheduler is `crate::scheduler` (`Scheduler::start` in `main.rs`, handle in `AppState.checks`). D4 added the `services` table (`sentinel_store::services`: insert, for_host, set_params, set_state, delete) but no service API yet: add CRUD endpoints (with pause closing that service's problems, #30, and rename moving its `check_status`/`problems` rows) with D5 or E7. Probes implement `scheduler::Probe` and register in `main.rs` with `Probes::register` (D5 ICMP/TCP, D6 HTTP/TLS, D7 DNS/domain); params come from `services.params` (host TCP check: `{"port": n}`). Concurrency settings `scheduler.concurrency_*`. `Scheduler::stats` (poll lag p50/p95/max) is for D10. Check now: `POST /hosts/{id}/check-now`. Notes: `docs/dev/scheduler.md`, Help: `help/check-scheduling.md`.
- D5: probes are split: `sentinel-probes` measures (`icmp::Pinger`, `tcp::check`, `resolve`), `sentinel-server/src/probes.rs` judges (`PingParams`/`TcpParams` parse + `judge`, registered by `probes::all()`). Follow "Adding a probe" in `docs/dev/probes.md` for D6/D7. `probes::check_params(kind, params)` gives per-field errors: the service API (next PR, D5b) must call it. rustls uses the aws-lc-rs provider (ring's is deprecated). Packages (phase 4) need `ping_group_range` or CAP_NET_RAW; Docker allows ping by default. Help: `help/ping-and-port-checks.md`.
- D5b: services API is `crate::services` + `api/services.rs` (`/hosts/{id}/services`, `/services/{id}`, `/state`). Kinds without a parser (`http`, `tls`, `dns`, `domain`, `push`) accept any params object: D6, D7 and D8 must add theirs to `probes::check_params`. Rename/pause/delete keep `check_status`, `problems` and `series` (keyed by name) in step. Notes: `docs/dev/services.md`, Help: `help/services.md`.
- D6a: website checks are `HttpParams` + `Http` in `sentinel-server/src/probes.rs` over `sentinel_probes::http::HttpClient` (reqwest, rustls, no proxy, 1 MiB body cap). Secret-looking headers and URLs with user info are refused because params are plain JSONB: D6c must add sealed secret params (KeyRing) for basic/bearer/client-cert and never return them from the API. A `url` that is a path means `https://<target><path>`. Help: `help/website-checks.md`.
- D6b: certificate checks are `TlsParams` + `Tls` in `probes.rs` over `sentinel_probes::cert::check` (one handshake with a capturing verifier, x509-parser for the leaf). `cert::Trust::Roots` lets tests (and a future private-CA setting) trust given roots. rustls can't talk TLS 1.0/1.1, so those servers fail the handshake (documented). D7 domain expiry should reuse the `days_left`/`warn_days`/`crit_days` wording. Help: `help/certificate-checks.md`.
- D6c: services have sealed secrets (`services.secrets`, migration 0021, context `service:<id>:<field>`, write-only `secrets` in the service API, `secrets_set` names in views, `secrets_changed` in history). Website checks sign in with basic/bearer and client certificates (https only). Reuse this pattern for any per-check secret (D7/D8); phase 3 shared credentials can add a `credential_id`. Notes: "Secrets" in `docs/dev/services.md`.
- D7a: DNS checks are `DnsParams` + `Dns` in `probes.rs` over `sentinel_probes::dns` (hickory-resolver 0.26, no cache, absolute names, hosts file ignored). `dns::testing::serve` is a tiny UDP DNS server for tests (cfg(test) in the probes crate; server tests hand-build one A answer instead). D7b domain expiry should reuse `days_left`/`warn_days`/`crit_days` from `TlsParams` and keep lookup failures UNKNOWN. Help: `help/dns-checks.md`.
- D7b: domain expiry is `DomainParams` + `Domain` in `probes.rs` over `sentinel_probes::domain::DomainClient` (IANA RDAP bootstrap cached 24 h, WHOIS fallback via whois.iana.org referral). Any lookup error is UNKNOWN. `ProbeKind::min_timing` floors domain checks at 12 h / 1 h retry in `scheduler::specs`; other kinds needing a floor can use it. Default domain = last two labels of the host name (no public suffix list). Help: `help/domain-expiry.md`.
- D8: push checks are `crate::push` + `api/push.rs` (`/api/v2/push/{token}`, no sign-in; token `sntp_...` shown once, SHA-256 stored, migration 0022). Pings go to ingest with `CheckResult.passive = true` (HARD at once). `PushIntake` (in `AppState.push`) holds the ingest handle and in-memory rate limits; tests use `PushIntake::default()`. Late = `push_last_at` + period + grace in `sweep_stale`. Also fixed here: stale verdicts are HARD at once (plan: 3 quiet intervals = UNKNOWN), and the sweep uses `ProbeKind::min_timing` (domain checks were going UNKNOWN after 3 min). G1 push senders call the URL directly. Help: `help/push-checks.md`; notes `docs/dev/push.md`.
- D9a: the expression language is `sentinel_state::expr` (pure). `parse` gives `Expr` or `ExprError { at, message }`; `Expr::eval(&dyn Source, now)` gives `Evaluation { value: Option<f64>, calls }` (None = unknown). `Expr::needs()` says how much history to load per metric. D9b stores and runs triggers; D9c replays history. Help: `help/trigger-expressions.md`; notes `docs/dev/triggers.md`.
- D9b: triggers live in `triggers` + `trigger_state` (migration 0023) and run every 30 s (`sentinel_server::triggers::spawn_evaluator`, off with `SENTINEL_CHECKS=off`). Problems are keyed `(host, service, trigger name)`. For D9c reuse `triggers::Resolver`, `load_samples` (pass the week as `from..to`) and `decide`, and replay with `Expr::eval` at each sample time. E6 can show `TriggerView.status` (firing, unknown, output, per-call values). Help: `help/triggers.md`.
- D9c: `POST /api/v2/hosts/{id}/triggers/test` replays an expression over up to 7 days (`triggers::replay`, pure; `replay_times` evaluates at each sample, at most once a minute, max 10,080 steps). The trigger editor (E-tasks) shows `periods` (opened/cleared with values), `times_fired`, `firing_seconds`, `unknown_seconds`.
- D10: Sentinel's own health is metrics on host "sentinel" (created at first start, id in setting `system.host_id`; removed = stays removed) written every minute by `health::spawn_sampler` (only with checks on), plus 3 default triggers. `GET /api/v2/system/health` (`settings.manage`) gives rates, counts, components (`ok`/`slow`/`down`/`off`) and storage for E9's System health page. Later phases add a `Component` per new part (SNMP pool, trap receiver, flows, notifications). G1 can read poll lag and ingest rate from the same endpoint. Help: `help/system-health.md`; notes `docs/dev/self-monitoring.md`.
- G1: `crates/sentinel-loadtest` (targets, seed, push, report, cleanup; see `docs/dev/load-test.md`). Full size in the sandbox: 322 checks/s, poll lag p99 about 50 ms, 35 % of a core, about 490 MB. Fixed: API changes now share scheduler reloads (adding 20,000 services stalled before). G2: size disks at about 100 GB for 20,000 services (8.4 GB/day raw, 6x compression).
- G3: threat model `docs/dev/threat-model.md` (assets, attackers, boundaries, findings table, checks for later phases). Fixed: push token redacted in the request log, locked accounts hash a dummy password, Vite 8 / Vitest 5. Phase 2 owes a per-address sign-in limiter (findings 4 and 5). CI web job runs `npm audit`.
- G2: image = `v2/Dockerfile` (distroless, non-root, `sentinel-server healthcheck`), deploy = `v2/deploy/compose.yaml` + `example.env`, guide = `help/install-with-docker-compose.md` (Proxmox VM/LXC section, NPM, backups, restore, updates). CI job `v2 (image)` builds it and starts it with Compose. Notes `docs/dev/deploy.md`.
- G3a: cargo-deny and cargo-audit run in CI (deny.toml); G3 still owes the threat model, npm audit and the auth/session review.
- F2: `docs/dev/README.md` is the index of the developer notes. A PR that adds a table updates `data-model.md`; one that adds a crate, a background task or a step in the result path updates `architecture.md`; a new notes file gets a line in the index. A new check kind follows `adding-a-probe.md`. After adding a migration, `touch crates/sentinel-store/src/lib.rs` if a test runs without it (cargo does not see new `.sql` files).
- E4: the Hosts page groups by site by default; bulk edit, tag filter and CSV export are in. Shared inventory pieces (folders, tag groups, setting names, labels) are in `web/src/inventory/`; E7 and E8 should use them. Uptime and Model/OS columns from the mockup need phase 3 data.
- E9d: `/admin/audit` on `GET /audit`, `/audit/export.csv` and
  `POST /audit/verify`. A new audit action needs a kind in `actions()`
  (`api/audit.rs`; a test checks) and words in `web/src/audit/audit.ts`.
  "Forward to syslog" from the design comes with SIEM forwarding later.
- E9c: `/admin/tokens` (`web/src/tokens/`) and `/admin/system`
  (`web/src/system/`, reads `GET /system/health` every 15 seconds; a new
  `Component` shows by itself). Shared now: `ui/Chip`, `feedback/Confirm`.
- E9b: `/admin/settings` and `/admin/auth` on `GET`/`PUT /settings`
  (`web/src/settings/`). `/auth/me` has `server` (name, default theme and
  jokes). Mail settings move to Integrations when that page comes.
- E9a: `/admin/users` with parts in `web/src/users/`. New: `POST /users`,
  `PUT /users/{id}`, `POST /users/{id}/password`,
  `POST /users/{id}/second-step/reset`, all behind
  `Roles::check_may_change`. When AD arrives, its section joins this page
  and `source` starts to show.
- E8c: `/config/tags` with parts in `web/src/tags/`. Showing which rules use
  a group waits until something other than rules uses tags.
- E8b: `/config/rules` with parts in `web/src/rules/`. `time/zoned.ts`
  turns `datetime-local` text to and from moments in the shown time zone.
- E8a: `/config/folders` with parts in `web/src/folders/`. `GET /folders`
  now gives `hosts` per folder, with those below. Shared for E8b, E8c and
  E9: `canEverywhere`, `inventory/SettingDialog` (`SettingField`).
- E10: `/` is `web/src/pages/Overview.tsx`, a small version of the approved Overview (verdict, hosts not up, services in trouble); phase 2 puts the problems, charts and server health in. Getting started steps are in `web/src/overview/steps.ts`: phase 2 adds "Set up alerts". Search is `web/src/search/`; a page with a name people may not guess gets other words in `ALSO` in `search.ts`. Preference `getting_started` needs no migration.
- E7b (after the walk-through began): Add device became **Add host**. It asks what to monitor first, then shows a form for that (`web/src/pages/AddHost.tsx`, choices in `web/src/add/whats.ts`) and keeps the answer as `hosts.kind` (migration 0028), so the host's page shows only the quick actions and settings that fit (`web/src/host/host-kinds.ts`); phases 3 and 5 add SNMP devices and servers with an agent there. Services have Edit and Delete in their row. This replaces the layout in `add-device.png`.
- E7: `/config/hosts/new` was `web/src/pages/AddDevice.tsx` with `web/src/add/`. The checks it offers are `OFFERED` in `add/picks.ts`; phase 3's SNMP detection adds its finds there. `POST /hosts` takes `services`, all or nothing. `?folder=<id>` picks the folder.
- E6b: triggers are `web/src/host/TriggersTab.tsx` and `TriggerDialog.tsx`, also on a service's page for the triggers under it. `GET /hosts/{id}/metrics` lists the names an expression can use.
- E5: `/hosts/:id` is `web/src/pages/HostDetail.tsx` with its parts in `web/src/host/`; see `docs/dev/host-pages.md`. E6 reuses `StateChanges`, `ProblemTable`, `OpenProblems` and `OnOffDialog` (they take a service too); E7 reuses `HostFields` with `host-draft.ts`. State changes are logged by a trigger on `check_status` (migration 0026). `/status/hosts` and `/status/services` take `host_id` and `service_id` for one row. Browser tests that add hosts go in `e2e/*.changes.spec.ts`. Downtime, acknowledge and saved results wait for phase 2.
- E6a: `/services/:id` is `web/src/pages/ServiceDetail.tsx`. Every kind of check and its settings are described in `web/src/service/kinds.ts`, which drives the form, the thresholds table and the lines on graphs: a new probe kind or setting needs an entry there. E7 can use `ServiceFields` for the checks it offers. `status/Graph.tsx` is the large graph with axes.
- E2: live updates and lists are described in `docs/dev/live-and-lists.md`. A live page gives its query `meta: LIVE`; a table whose changes it shows needs a trigger like migration 0025's. The Hosts and Services pages exist with filters, columns, saved views and small graphs; E5 makes names lead to detail pages (a host's name opens its services until then). Demo states are in `web/e2e/demo-states.sql`.
- E3b: the profile page (`web/src/pages/Profile.tsx`, `ProfileSecurity.tsx`). Preferences are `users.preferences` (migration 0024): add one in `accounts/preferences.rs` and `web/src/prefs/prefs.ts`. Wrap requests to `RecentMfa` endpoints in `useStepUp()`. "How you get alerted" joins the page in phase 2. People cannot change their own name or email yet; an administrator does that (E9).
- E3a: sign-in, setup, forced password change and the email-link pages are described in `docs/dev/web.md` ("Signing in and setup"). `registerPasskey`, `ChangePassword`, `RecoveryCodes` and `QrCode` in `web/src/auth/` are meant for the profile page (E3b) too. The admin password reset has no page yet (E9). Playwright now starts two servers: 3199 (demo data) and 3198 (empty, for setup).
- E1: the web app's shell, API client, session gate, preferences and time display are described in `docs/dev/web.md`. Add a page by giving its entry in `web/src/app/pages.ts` a `load`. `SENTINEL_CHECKS=off` starts the server without the scheduler and stale sweep; `scripts/demo.sh` uses it for the demo database that Playwright and screenshots run against. The CI `web` job uses Node 22.
- F1: every article in `v2/help/` must be listed in `v2/help/index.json` (its group and how-to or reference), and every link to an article or heading must exist, or the web build and its tests fail. Pages name their article with `help:` in `pages.ts`. A new page is `load`ed there; a detail page sets `parent` and calls `useCrumb(name)`. Search synonyms are in `web/src/help/search.ts`. Notes: "Help wiki" in `docs/dev/web.md`.
