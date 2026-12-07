# Sentinel in Rust: design

**Status:** Draft, waiting for the owner's review. Nothing here is approved yet.
**Date:** 2026-12-06
**Branch:** `rewrite/rust`. `main` and `dev` stay untouched until the owner decides otherwise.

## 1. Why

Sentinel was built to replace an UptimeRobot subscription. Since then it has grown into
three products: an uptime monitor, a network monitoring system (SNMP, MIBs, L2 topology,
faceplates, site maps, UPS) and a reporting suite. That's about 65k lines of Go and 48k of
React running on TimescaleDB. Network monitoring now moves to a dedicated tool (Checkmk
is being evaluated), and Sentinel goes back to one job:

> **Be the first, trustworthy answer when something goes down.**

The rewrite is in Rust. It takes its structure from Checkmate (bluewave-labs/Checkmate):
probes are one module per monitor kind, the scheduler is separate from the API, and the
agent lives in its own repo. It does not copy Checkmate's MongoDB or its large frontend.

## 2. Goals and non-goals

### Goals (v1)

1. Replace UptimeRobot for a homelab or small office: HTTP/S, keyword, ping, TCP port, DNS,
   push/heartbeat, TLS certificate expiry and domain expiry monitors.
2. Alerts you can trust:
   - retries and a confirmation re-check before declaring something down
   - recovery notices that include how long the outage lasted
   - dependencies, so one upstream outage sends one message instead of fifty
   - maintenance windows
3. Alerts you can act on: what failed, the exact error, since when, and a link.
4. Incidents with a timeline, acknowledgement and notes.
5. Public status pages.
6. Uptime and SLA reports with CSV export.
7. A few users (admin and viewer) and API tokens.
8. One binary with one SQLite file, deployable as a single container. It runs on the
   same network as the things it watches; nothing assumes a VPS.
9. Handle **hundreds of monitors** comfortably. The design target is 500 monitors at
   60-second intervals on a Raspberry Pi 4 class machine.
10. Define the **agent protocol** now so the server is ready for the agent (phase 2).

### Non-goals (v1)

- SNMP, MIBs, L2 topology, faceplates, site maps, UPS, network tools and custom dashboards.
  These belong to Checkmk. Sentinel only pings or TCP-checks a switch and can link to
  its page in another tool (`external_url` on a monitor).
- Postgres. Storage sits behind one module so it could be added later, but v1 is SQLite only.
- TOTP, invitations, audit log, scheduled or emailed reports, PDF export, recurring
  maintenance windows, importing from the Go version or from UptimeRobot. All of these are
  listed under "Later" (§13).
- Multi-location probing or distributed workers.

## 3. Shape of the system

```
                    ┌──────────────────────────── sentinel (one binary) ───────────────────────────┐
 browser ──HTTP──▶  │ api (axum) ──▶ db (sqlx/SQLite) ◀── scheduler ──▶ probes (http,tcp,ping,...)  │
 status page ─────▶ │    │                ▲                  │                                     │
 push URL ────────▶ │    │                │                  ▼                                     │
 agent ──report───▶ │    └──── events (broadcast) ◀── incident engine ──▶ notifier ──▶ email/ntfy/…│
                    │                                   retention job · backup job · watchdog      │
                    └──────────────────────────────────────────────────────────────────────────────┘
```

- **api**: REST under `/api/v1`, public status JSON under `/api/public`, push and agent
  ingest endpoints, a server-sent events stream for the live UI, and the embedded web UI.
- **scheduler**: one lightweight task per active monitor. Each check is spread over the
  interval with jitter, timeouts are enforced, and a failure triggers a quicker re-check.
- **probes**: one module per monitor kind, each with typed config and one async function.
  This is the Rust form of Checkmate's provider registry: a `match` on an enum rather than
  a runtime registry, so a forgotten kind is a compile error.
- **incident engine**: a pure state machine. Given a monitor's state and a new result, it
  returns the events to persist and notify. It has no I/O, so it is easy to test exhaustively.
- **notifier**: renders messages and delivers them per channel, with a short batching window.
- **retention**: rolls raw results up into hourly and daily summaries and prunes old raw data.
- **backup**: nightly online snapshot of the database.
- **watchdog**: optional outbound heartbeat so something outside can notice Sentinel is down.

## 4. Repository layout (branch `rewrite/rust`)

The Go backend, React frontend, compose files and scripts are deleted on this branch.
They remain on `main` for reference (`git show main:backend/...`).

```
Cargo.toml                 workspace
crates/
  sentinel/                the server binary
    src/main.rs            CLI, wiring, shutdown
    src/config.rs          CLI and env config
    src/db/                pool, migrations, one file per table group
    src/probe/             mod.rs (ProbeResult, run), http, tcp, ping, dns, tls, domain
    src/scheduler.rs
    src/incident.rs        pure incident state machine
    src/notify/            mod.rs (dispatcher), render, email, webhook, ntfy, slack, discord, telegram
    src/api/               router, error, auth, and one file per resource
    src/retention.rs
    src/backup.rs
    src/watchdog.rs
    migrations/            sqlx SQLite migrations
  sentinel-proto/          agent protocol types (serde), shared with the agent repo
web/                       frontend (after the UI design is approved; see §11)
docs/
Dockerfile, compose.yaml
```

## 5. Data model (SQLite)

Times are stored as unix milliseconds (`INTEGER`, UTC). The API speaks RFC 3339 UTC.
The database runs with `journal_mode=WAL`, `foreign_keys=ON`, `busy_timeout=5000` and
`synchronous=NORMAL`.

| Table | Purpose / key columns |
|---|---|
| `monitors` | `id`, `name`, `kind`, `spec` (JSON, typed per kind), `interval_s`, `timeout_s`, `retries`, `retry_interval_s`, `paused`, `group_name`, `parent_id` (FK monitors, nullable), `agent_id` (FK agents, nullable: NULL means the server runs it), `push_token` (push kind only, unique), `sla_target` (e.g. 99.9, nullable), `external_url`, `alerts_enabled` (bool, default true; see §8), `created_at`, `updated_at` |
| `check_results` | `monitor_id`, `ts`, `status` (0 down, 1 up, 2 warning), `latency_ms` (nullable), `message` (NULL when up). Index `(monitor_id, ts)`. Raw data. |
| `rollups_hourly`, `rollups_daily` | `monitor_id`, `bucket_ts`, `checks`, `up`, `down`, `warning`, `latency_avg_ms`, `latency_p95_ms`, `latency_max_ms`. PK `(monitor_id, bucket_ts)`, `WITHOUT ROWID`. |
| `monitor_state` | `monitor_id` PK, `status`, `since`, `consecutive_failures`, `last_check_at`, `last_message`. The incident engine's persisted state, so a restart doesn't re-alert. |
| `incidents` | `id`, `monitor_id`, `started_at`, `resolved_at` (nullable), `cause` (first error), `acknowledged_at`, `acknowledged_by`, `suppressed_by_parent` (bool). Partial unique index: one open incident per monitor. Kept forever; they are the source of truth for downtime. |
| `incident_events` | `id`, `incident_id`, `ts`, `kind` (`opened`, `notified`, `notify_failed`, `acknowledged`, `note`, `resolved`), `detail`, `user_id`. The timeline. |
| `maintenance_windows` | `id`, `name`, `starts_at`, `ends_at`; join table `maintenance_monitors`. One-off windows only in v1. |
| `channels` | `id`, `name`, `kind`, `config` (JSON), `applies_to_all` (bool), `enabled`; join table `monitor_channels`. |
| `users` | `id`, `username` (unique, case-insensitive), `password_hash` (argon2id), `role` (`admin` or `viewer`), `created_at`. |
| `sessions` | `token_hash` (SHA-256) PK, `user_id`, `created_at`, `expires_at`. |
| `api_tokens` | `id`, `user_id`, `name`, `token_hash`, `created_at`, `last_used_at`. |
| `status_pages` | `id`, `slug` (unique), `title`, `description`; join table `status_page_monitors` (`page_id`, `monitor_id`, `position`, `display_name`). |
| `agents` | `id`, `name`, `token_hash`, `report_interval_s` (default 30), `last_seen_at`, `version`, `hostname`, `os`, `created_at`. |
| `settings` | `key`, `value`. |

**Secrets** (SMTP passwords, bot tokens) are stored in plain text in the database. The
data directory is created `0700` and the database file is `0600`. Backups contain the
secrets, and the UI says so where you download them. Encrypting with a key kept in the
same directory would only look like protection.

### Size budget

500 monitors × 1,440 checks/day × 14 days ≈ 10M raw rows. Messages are only stored for
failures, so a row is about 40 bytes and the raw data stays under about 600 MB. Hourly
rollups are kept 2 years (≈ 9M rows); daily rollups and incidents are kept forever.
Raw retention (`retention.raw_days`, default 14) and hourly retention
(`retention.hourly_days`, default 730) are settings.

## 6. Monitors and probes

Every probe returns:

```rust
pub struct ProbeResult { pub status: Status, pub latency_ms: Option<u32>, pub message: Option<String> }
pub enum Status { Up, Down, Warning }
```

`message` is the human-readable error that ends up in the alert. It must be specific:
"connection refused", "timed out after 10s", "HTTP 503", "keyword 'OK' not found",
"certificate expires in 6 days", "NXDOMAIN".

| Kind | Spec fields (defaults) | Down when | Warning when |
|---|---|---|---|
| `http` | `url`, `method` (GET), `headers`, `body`, `expected_status` ("200-399"), `keyword` {`text`, `present`: true}, `follow_redirects` (true), `verify_tls` (true), `cert_warn_days` (14, HTTPS only) | connect, TLS or timeout error; status not expected; keyword rule fails | HTTPS certificate expires within `cert_warn_days` |
| `tcp` | `host`, `port` | connect fails or times out | never |
| `ping` | `host`, `count` (3) | no replies | some packets lost |
| `dns` | `name`, `record_type` (A, AAAA, CNAME, MX, TXT, NS), `resolver` (system), `expected` (optional list; the result set must contain every entry) | resolution error, empty answer, expected entry missing | never |
| `tls` | `host`, `port` (443), `sni` (= host), `warn_days` (14) | handshake fails, certificate expired or invalid | expires within `warn_days` |
| `domain` | `domain`, `warn_days` (30) | registration expired | expires within `warn_days`. Checked via RDAP; the interval is clamped to at least 12h. RDAP lookup failures give Warning, never Down. |
| `push` | `grace_s` (60) | no push within `interval_s + grace_s`, or a push with `status=down` | never |
| `agent` | (created automatically, one per agent) | no report within 3 × the agent's `report_interval_s` | never |

Monitors with `agent_id` set (phase 2) are run by that agent and reported through the
agent protocol. The server never schedules them.

**Validation:**
- `interval_s` is 20 to 86,400 (domain monitors: at least 43,200).
- `timeout_s` is 1 to 60 and less than `interval_s`.
- `retries` is 0 to 10 (default 2) and `retry_interval_s` is 10 to `interval_s` (default 20).
- URLs must be http or https; hosts must not be empty.
- A monitor's `parent_id` must not form a cycle.

**Ping permissions:** ping uses unprivileged ICMP sockets where the OS allows it. Docker's
default `net.ipv4.ping_group_range` does. Otherwise it needs `CAP_NET_RAW`. If neither
works, the monitor goes Down with the message "ping not permitted: run with CAP_NET_RAW
or set net.ipv4.ping_group_range", not a generic error.

## 7. Scheduling and incidents

### Scheduler

- Each active monitor gets a task. The first check is delayed by a random jitter in
  `[0, interval)`, so 500 monitors don't fire at once.
- Each check runs under `timeout_s`. A probe that overruns gives Down with
  "timed out after Ns".
- Concurrency is capped at 64 probes in flight, configurable.
- After a failure while Up, the next check runs after `retry_interval_s`, not `interval_s`.
- Monitor changes through the API (create, update, pause, delete) reach the scheduler as
  commands; only that monitor's task restarts.
- Results go through a bounded channel to a writer task that batches inserts (≤ 1 s or
  200 rows). A slow disk never stalls probes; if the channel is full, the oldest pending
  write is dropped and a warning is logged.

### Incident engine (pure)

The input is the monitor's `MonitorState`, a `ProbeResult`, `now`, and a context:
`retries`, `in_maintenance`, `parent_down`. The output is the new state plus a list of
`Event`s.

1. **Up, then a Down result:** increment `consecutive_failures`. When it exceeds
   `retries`, go Down: `OpenIncident`, then `Notify(Down)`. Until then, nothing visible
   happens.
2. **Down, then an Up or Warning result:** `ResolveIncident`, then `Notify(Recovered,
   duration)`.
3. **Entering or leaving Warning:** `Notify(Warning)` once, and `Notify(WarningCleared)`
   once. Warnings never open incidents and never count as downtime.
4. **In maintenance:** results are still recorded, but no incident opens and nothing is
   notified. If the monitor is still failing when the window ends, the next check opens
   the incident normally, as if it had just started.
5. **Parent Down when a child goes Down:** the incident opens with
   `suppressed_by_parent = true` and no notification is sent. The parent's Down
   notification lists suppressed children ("plus 12 dependent monitors"). If the parent
   recovers and the child is still down, the child is notified then. Children are
   suppressed the same way when the parent has alerts off (§8). Sentinel then sends
   nothing, and the other tool that owns the parent sends the one alert.
6. **Restart:** state is loaded from `monitor_state` and open incidents. Open incidents
   are the truth; a restart never re-sends an alert.

**Uptime %** for a window is `1 − (downtime ÷ window)`. Downtime is the total time covered
by incidents overlapping the window, minus any part that overlaps maintenance. It is not
computed from check counts. Check counts and latency come from rollups.

## 8. Notifications

- **Channel kinds:**
  - `email`: SMTP host, port, `tls` (none, starttls, tls), username, password, from, to[]
  - `webhook`: URL, optional headers, documented JSON payload
  - `ntfy`: server URL, topic, optional token; priority 5 for Down, 3 otherwise
  - `slack`: incoming webhook URL
  - `discord`: webhook URL
  - `telegram`: bot token, chat id
- **Routing:** a monitor notifies every channel where `applies_to_all` is set, plus the
  channels linked to it in `monitor_channels`.
- **Alerts off** (`alerts_enabled = false`): the monitor is still checked, still opens
  and resolves incidents (so it still counts for uptime and reports), and still acts as
  a parent. It never sends a notification. This avoids double alerts: a switch or
  router that a dedicated network tool already alerts on is added to Sentinel only as a
  silent parent. Its incident timeline gets one `note` event saying alerts are off
  for this monitor, so the missing notification has an explanation. The UI marks such
  monitors with a muted-bell icon and the words "alerts off".
- **Content:** every message carries the monitor name and status (DOWN, RECOVERED,
  WARNING, WARNING CLEARED), the target, the probe message, the start time and (on
  recovery) the duration, a link `{base_url}/incidents/{id}`, and the suppressed-children
  count when there is one.
- **Batching:** events for a channel are held for `notify.batch_window_s` (default 10;
  0 disables). If more than one event collects, they go out as a single digest message.
- **Delivery:** 3 attempts with backoff (2 s, 10 s). Each outcome is written to the
  incident timeline (`notified` or `notify_failed` with the error).
- A **test** endpoint per channel sends a sample message and returns the delivery error
  verbatim.

## 9. API, auth and the live stream

- **Auth:**
  - First run: when no user exists, `POST /api/v1/setup` creates the first admin. It
    returns 409 once any user exists.
  - Login: sets an HttpOnly, SameSite=Lax session cookie (`sentinel_session`). It lasts
    30 days and slides on use.
  - API tokens: `Authorization: Bearer stl_<random>`. Only the SHA-256 hash is stored.
  - CSRF: for cookie-authenticated requests that change data, an `Origin` header that is
    present must match the base URL or Host, and the body must be JSON.
  - Login is rate-limited to 10 failures per IP per 15 minutes.
- **Roles:** `viewer` can read everything except users, tokens and channel secrets. Only
  `admin` can change data.
- **One error shape:** `{"error": {"code": "snake_case", "message": "Human text"}}`
  with the right status code. Validation errors add `"fields": {"interval_s": "…"}`.
- **Live stream:** `GET /api/v1/events` (SSE) emits `monitor_status`, `check_result`
  (throttled to 1 per monitor per 5 s), `incident_opened`, and `incident_resolved`.
- **Push:** `GET|POST /api/push/{token}?status=up|down&msg=...&latency=...`.
  Unauthenticated (the token is the secret). Returns 200 `{"ok":true}` or 404.
- **Public:** `GET /api/public/status/{slug}` returns the page, each monitor's current
  status, 90 daily uptime values, and open incidents. No auth, cached 30 s. A status page
  never reveals targets (URLs, hosts).

Resource list: monitors (plus pause, resume, `check-now`, results, uptime), incidents
(list, detail, acknowledge, note), channels (plus test), maintenance windows, status
pages, reports (JSON and CSV), users, API tokens, agents, settings, backups.

## 10. Agent protocol (server side in v1; the agent itself is phase 2)

The agent is a separate repo with a name still to be picked. It depends on the
`sentinel-proto` crate from this repo through git. The protocol uses HTTPS JSON. **The
agent always connects to the server, never the other way round.** That way no ports open
on the agent's host, it works across NAT and VLANs, and setup is "install, paste URL and
token".

- An admin creates an agent in Sentinel. The token `sta_<random>` is shown once. An
  `agent`-kind monitor is created with it.
- `GET /api/agent/v1/config` (Bearer agent token) → `AgentConfig { report_interval_s,
  checks: Vec<AgentCheck { monitor_id, interval_s, timeout_s, spec } > }`. These are the
  monitors assigned to this agent. The agent re-fetches the config every report.
- `POST /api/agent/v1/report` → `Report { agent_version, hostname, os, sent_at,
  results: Vec<AgentCheckResult { monitor_id, ts, status, latency_ms, message }>,
  metrics: Option<HostMetrics> }`. Results go through the same writer and incident engine
  as server-run checks. Results for monitors not assigned to the agent are rejected
  individually (counted in the response); the rest of the report is accepted.
  - The agent buffers results while the server is unreachable and sends them later.
    The server accepts results up to 24 h old and ignores older ones. Late results are
    stored, but they only drive the incident engine if they are newer than the monitor's
    `last_check_at`.
- `HostMetrics` (CPU %, load, memory, disks, network, containers) is defined in the
  proto crate now. The server accepts and drops it in v1; storing and charting it is
  phase 2.
- Agent silence is detected by the `agent` monitor (§6) and alerts like any other monitor.

## 11. Web UI: design review first

The owner wants to see the redesign before any UI is built. So the UI is done in two
steps, and **no frontend code is written until step 1 is approved**:

1. **Design mockups** (plan `2026-12-06-ui-design-mockups.md`): static HTML/CSS mockups
   with realistic fake data, covering every v1 screen. There are two visual directions
   for the overview, then the chosen direction applied to all screens.
2. **UI implementation plan**, written only after approval: React + TypeScript + Vite in
   `web/`, built into `web/dist` and embedded in the binary (`rust-embed`), using the SSE
   stream for live updates.

The principles the mockups must follow:
- **Problems first.** The overview leads with what's down or warning; when everything is
  fine, it says so in one line.
- **Dense, scannable list.** Hundreds of monitors must fit and be searchable and
  filterable by group, status and kind. No card grid.
- **One click from an alert to the answer.** The incident page shows the error, the
  timeline, recent results and the parent or dependent context.
- Status is never shown by colour alone: there is always an icon or a word too.
- Light and dark themes; the owner decides at review time whether both are worth keeping.

## 12. Operations

- **Config** comes from CLI flags or env only for things needed before the database
  opens:
  - `SENTINEL_LISTEN` (`0.0.0.0:3000`)
  - `SENTINEL_DATA_DIR` (`./data`, `/data` in the container)
  - `SENTINEL_BASE_URL` (used in alert links)
  - `SENTINEL_LOG` (`info`)

  Everything else lives in `settings`.
- **Backups:** nightly at 03:00 local time, `VACUUM INTO` to
  `{data}/backups/sentinel-YYYYMMDD-HHMM.db`, keeping 7 (`backup.keep`). An admin can
  trigger one and download it. Restore is offline: `sentinel restore <file>` checks that
  it is a Sentinel database with a compatible migration version, moves the current file
  aside as `sentinel.db.pre-restore`, and copies the backup in.
- **Watchdog** (optional): if `watchdog.url` is set, Sentinel sends a GET to it every
  `watchdog.interval_s` (60) while the scheduler is healthy. The scheduler counts as
  healthy when a check has completed in the last 2 minutes or there are no active monitors.
  It is meant for an external dead-man's switch such as healthchecks.io. Nothing depends
  on it.
- **Container:** a multi-stage Dockerfile produces a small image with the static binary,
  running as a non-root user, with `/data` as a volume. `compose.yaml` has one service.
  The docs cover ping permissions.
- **Logs:** structured `tracing` output to stdout.
- **Health:** `GET /healthz` returns 200 when the database is reachable.

## 13. Later (not v1, in rough order)

1. The agent (phase 2): separate repo, host metrics, Docker containers, local checks.
2. Monthly emailed SLA report, and PDF export.
3. Recurring maintenance windows.
4. TOTP for admins.
5. Import from UptimeRobot (API export) and from the Go Sentinel.
6. Optional Postgres backend.

## 14. Open questions for the owner

1. The agent's name, and when to create its repo (it isn't needed until phase 2).
2. Light and dark themes, or dark only (decided at the mockup review).
3. Whether the branch eventually replaces `main` outright, or ships as a new major version
   alongside it.
