# Sentinel Rust Core Server Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

> **Status: DRAFT. Do not start until the owner approves the spec and this plan.**

**Goal:** A headless Sentinel server in Rust. It runs every v1 monitor kind, opens and resolves incidents, sends notifications, serves the REST API, status-page JSON, push endpoints and the agent protocol, keeps SQLite small through rollups, and backs itself up. The web UI is a separate plan that waits on the design review.

**Architecture:** A Cargo workspace with a `sentinel` crate (a lib and a thin bin) and a `sentinel-proto` crate. The scheduler runs probes, which are one module per monitor kind dispatched by `match`. Results flow through a batching writer into SQLite and through a pure incident state machine whose events go to the notifier and an SSE broadcast. axum serves everything on one port.

**Tech Stack:** Rust stable, edition 2024. Crate versions are floors, so take the latest with `cargo add`:
- Server and runtime: tokio 1.54, axum 0.8, tower-http 0.7, reqwest 0.13 (rustls)
- Storage: sqlx 0.9 (sqlite, runtime-tokio, migrate)
- Probes: hickory-resolver 0.26, surge-ping 0.9, tokio-rustls 0.26, x509-parser 0.18
- Notifications: lettre 0.11 (tokio, rustls)
- Auth: argon2 0.6
- Utilities: serde and serde_json, time 0.3, uuid 1, clap 4.6, tracing and tracing-subscriber 0.3, thiserror, anyhow
- Testing: wiremock 0.6, tempfile 3, rcgen (test-only, for self-signed certificates)

**Spec:** `docs/superpowers/specs/2026-12-06-rust-rewrite-design.md`. Section numbers (§) below refer to it.

## Global Constraints

- Work on branch `rewrite/rust` (or `feature/*` branches cut from it and fast-forwarded back). Never push to or merge into `main` or `dev`.
- Test first: write the failing test, run it and see it fail, then make it pass.
- Gate for every task: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` from the repo root. If the host has no Rust toolchain, run the same command in a container:
  ```
  docker run --rm -u $(id -u):$(id -g) -e CARGO_HOME=/tmp/cargo -v "$PWD":/w -w /w rust:1 sh -c '<cmd>'
  ```
- SQL uses runtime-checked `sqlx::query`/`query_as` (no `query!` macros), so building never needs `DATABASE_URL`. Migrations are embedded with `sqlx::migrate!("./migrations")`.
- Migrations: `crates/sentinel/migrations/NNNN_name.sql`. Never edit one that has been committed; add a new one.
- Time:
  - DB columns hold unix milliseconds (`i64`, UTC).
  - Code uses `time::OffsetDateTime`. Helpers are `db::to_ms(OffsetDateTime) -> i64` and `db::from_ms(i64) -> OffsetDateTime`.
  - The API serialises RFC 3339 UTC.
  - Anything time-dependent takes `now` as a parameter, or uses `tokio::time` so tests can run with `start_paused = true`.
- Tests touch the network only on `127.0.0.1`/`localhost`. Tests that need the internet or raw sockets are `#[ignore]` with a comment saying why.
- Fixtures use made-up names, `*.example` domains and `127.0.0.1`. No real hosts, no work data.
- Errors shown to users (probe messages, API errors) are specific, plain English, and never a Rust `Debug` dump.
- `git add` takes explicit paths only. Commit messages are plain-language and conventional (`feat:`, `fix:`, `chore:`, `test:`, `docs:`).

## Review Focus

1. **A restart during an outage must not re-alert and must not lose the incident.** Recovery after the restart still sends RECOVERED with the full duration. Test in Task 8.
2. **A monitor edited mid-outage** (interval or retries changed) keeps its open incident, and its task restarts with the new settings. Deleting a monitor with an open incident closes nothing silently: the incident is deleted along with the monitor. Test in Task 8.
3. **A parent and its children going down at once** gives exactly one notification, regardless of which check finishes first. A child that finishes before the parent is held for the batch window and folded into the parent's digest. Test in Task 9.
4. **A hung target** (TCP accepts but never responds, or DNS never answers) must not hold a scheduler slot past `timeout_s`. 500 monitors with 50 hung must still check the other 450 on time. Test in Task 8.
5. **Notification channel failure** (bad SMTP password, webhook 500) is visible on the incident timeline with the real error, and never blocks other channels or the scheduler. Test in Task 9.

---

### Task 1: Workspace scaffold, legacy removal, health endpoint, CI

**Files:**
- Delete: `backend/`, `frontend/`, `deploy/`, `docker-compose*.yml`, `install.sh`, `repair.sh`, `GETTING_STARTED.md`, `.github/workflows/docker-build.yml`
- Create: `Cargo.toml` (workspace, `members = ["crates/*"]`, `resolver = "3"`), `rust-toolchain.toml` (channel `stable`, components rustfmt and clippy), `.gitignore` (`/target`, `/data`, `web/dist`, `web/node_modules`)
- Create: `crates/sentinel/Cargo.toml` (lib + bin `sentinel`), `src/lib.rs`, `src/main.rs`, `src/config.rs`, `src/api/mod.rs`
- Create: `crates/sentinel-proto/Cargo.toml`, `src/lib.rs` (empty, filled in by Task 13)
- Create: `.github/workflows/ci.yml`: on push and PR to `rewrite/rust`, run the gate command
- Modify: `CLAUDE.md` (rewrite for the Rust codebase: stack, layout, commands, the conventions in Global Constraints), `README.md` (short: "Rust rewrite in progress, see spec")
- Test: `crates/sentinel/tests/health.rs`, `crates/sentinel/tests/common/mod.rs`

**Interfaces:**
- Produces:
  - `config::Config { listen: SocketAddr, data_dir: PathBuf, base_url: Option<Url>, log: String }`, parsed by clap with env fallbacks `SENTINEL_LISTEN`, `SENTINEL_DATA_DIR`, `SENTINEL_BASE_URL`, `SENTINEL_LOG` and the defaults from §12
  - `api::router(state: AppState) -> axum::Router`
  - `AppState` (Clone; filled in by later tasks)
  - `sentinel::run(config, shutdown: impl Future) -> anyhow::Result<()>`
  - Test helper `common::TestApp::spawn() -> TestApp { addr, client: reqwest::Client, data_dir: TempDir }`, which binds `127.0.0.1:0`

- [ ] **Step 1:** Create the branch layout and delete the legacy files listed above. Write the workspace files and an empty crate that builds.
- [ ] **Step 2: Write the failing test** `health_returns_ok`: `GET /healthz` → 200, body `ok`.
- [ ] **Step 3:** Run `cargo test -p sentinel --test health`. Expected: FAIL (no route).
- [ ] **Step 4:** Implement `config`, `run` (tracing init, bind, axum serve with graceful shutdown) and the `/healthz` route. Task 2 makes health check the DB.
- [ ] **Step 5:** Run the gate. Expected: PASS.
- [ ] **Step 6:** Write `CLAUDE.md`, `README.md` and `ci.yml`.
- [ ] **Step 7: Commit:** `chore: start the Rust rewrite: workspace, health endpoint, CI`

### Task 2: Database layer and schema

**Files:**
- Create: `crates/sentinel/src/db/mod.rs`, `crates/sentinel/migrations/0001_init.sql`
- Test: `crates/sentinel/src/db/mod.rs` (unit tests)

**Interfaces:**
- Produces:
  - `db::Db` (wraps `SqlitePool`, Clone)
  - `Db::open(path: &Path) -> Result<Db>`: creates the parent dir `0700`, the file `0600`, WAL, `foreign_keys`, `busy_timeout=5000`, `synchronous=NORMAL`, and runs migrations
  - `Db::open_memory() -> Result<Db>` for tests (shared-cache in-memory, max 1 connection)
  - `Db::ping() -> Result<()>`
  - `to_ms`, `from_ms`
  - Every table and index from §5, exactly as named there. `status` columns use `INTEGER CHECK (status IN (0,1,2))`. `kind` columns use `TEXT NOT NULL CHECK (kind IN (...))`.

- [ ] **Step 1: Write failing tests:**
  - `migrations_apply_on_fresh_file` (tempfile; open twice, and the second open is a no-op)
  - `foreign_keys_enforced` (inserting a `check_results` row for monitor 999 errors)
  - `one_open_incident_per_monitor` (a second open incident for the same monitor errors; a second incident after resolving the first succeeds)
  - `data_file_permissions` (unix: the db file mode is `0o600` and the dir is `0o700`)
- [ ] **Step 2:** Run `cargo test -p sentinel db::`. Expected: FAIL.
- [ ] **Step 3:** Write `0001_init.sql` and `Db`. Health now calls `db.ping()`, and `AppState` holds `db`.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: SQLite storage and initial schema`

### Task 3: Monitor model and repository

**Files:**
- Create: `crates/sentinel/src/model.rs`, `crates/sentinel/src/db/monitors.rs`
- Test: same files (unit tests)

**Interfaces:**
- Produces (in `model.rs`):
  - `enum Status { Up, Down, Warning }` (serde lowercase; `to_db() -> i64` with 1/0/2; `from_db`)
  - `enum MonitorSpec`, serde `tag = "kind"`, snake_case, with variants `Http(HttpSpec)`, `Tcp(TcpSpec)`, `Ping(PingSpec)`, `Dns(DnsSpec)`, `Tls(TlsSpec)`, `Domain(DomainSpec)`, `Push(PushSpec)`, `Agent { agent_id: i64 }`. The field names and defaults are exactly those in §6, filled by serde defaults.
  - `struct Monitor { id, name, spec: MonitorSpec, interval_s: u32, timeout_s: u32, retries: u8, retry_interval_s: u32, paused: bool, group_name: Option<String>, parent_id: Option<i64>, agent_id: Option<i64>, push_token: Option<String>, sla_target: Option<f64>, external_url: Option<String>, alerts_enabled: bool, created_at, updated_at }` (`alerts_enabled` defaults to true when omitted from API input)
  - `struct NewMonitor` (the same fields without id or timestamps; push_token is generated)
  - `fn validate(&NewMonitor) -> Result<(), FieldErrors>`, where `FieldErrors = BTreeMap<String, String>`. It applies every rule in §6.
- Produces (in `db/monitors.rs`): `insert`, `get`, `list`, `update`, `delete`, `set_paused`, `list_active_server_run` (not paused and `agent_id IS NULL`), `get_by_push_token`, and `ancestors(id) -> Vec<i64>` (used for the cycle check).

- [ ] **Step 1: Write failing tests:**
  - `spec_defaults_fill_in`: `{"kind":"http","url":"https://a.example"}` deserialises with method GET, expected_status "200-399", follow_redirects true, verify_tls true, cert_warn_days 14
  - `validate_rejects`, a table of cases, each asserting the field key: interval 19 → `interval_s`; timeout ≥ interval → `timeout_s`; `ftp://` URL → `spec.url`; domain interval 3600 → `interval_s`; retries 11 → `retries`
  - `parent_cycle_rejected`: A→B, then setting B's parent to A errors on `parent_id`
  - `crud_roundtrip` on `Db::open_memory`
  - `alerts_enabled_defaults_true`: `NewMonitor` JSON without the field gives true, and it round-trips false through the DB
  - `push_token_unique_and_only_for_push`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Expected status strings parse as comma-separated codes and ranges (`"200-299,301"`) via `fn parse_status_set(&str) -> Result<Vec<RangeInclusive<u16>>>`.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: monitor model, validation and repository`

### Task 4: Probe framework, TCP and HTTP probes

**Files:**
- Create: `crates/sentinel/src/probe/mod.rs`, `probe/tcp.rs`, `probe/http.rs`
- Test: `crates/sentinel/tests/probe_http.rs`, unit tests in `tcp.rs`

**Interfaces:**
- Produces:
  - `probe::ProbeResult { status: Status, latency_ms: Option<u32>, message: Option<String> }`
  - `ProbeResult::up(latency)`, `::down(msg)`, `::warning(latency, msg)`
  - `trait Prober: Send + Sync + 'static { fn probe(&self, m: &Monitor) -> impl Future<Output = ProbeResult> + Send; }`
  - `struct RealProber { http: reqwest::Client (no redirects; redirects handled per spec), insecure_http: reqwest::Client, resolver: TokioResolver }`, whose `probe` dispatches with `match m.spec` and wraps the call in `tokio::time::timeout(m.timeout_s)`. A timeout gives `down("timed out after {n}s")`. `Push` and `Agent` return `unreachable!`; the scheduler never probes them.
  - `tcp::check(&TcpSpec) -> ProbeResult`
  - `http::check(&HttpClients, &HttpSpec) -> ProbeResult`

- [ ] **Step 1: Write failing tests** against a local axum server spun up in the test:
  - `http_200_is_up`: latency is set and message is None
  - `http_503_is_down_with_code`: message `"HTTP 503"`
  - `http_expected_status_custom`: expected "404" and the server returns 404 → Up
  - `http_keyword_missing`: message `"keyword 'healthy' not found"`
  - `http_keyword_must_be_absent`: `present:false`, body contains it → Down with `"keyword 'error' found"`
  - `http_redirect_not_followed_when_disabled`: a 302 with expected "200-299" → Down `"HTTP 302"`
  - `http_timeout`: the handler sleeps 3 s and timeout_s is 1 → Down `"timed out after 1s"`
  - `http_connection_refused`: a closed port → message starts with `"connection refused"`
  - `tcp_open_port_up` and `tcp_closed_port_down`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Map reqwest errors to the plain messages ("connection refused", "DNS lookup failed: …", "TLS error: …", "timed out after Ns"). HTTPS certificate expiry for `http` reuses `tls::cert_days_left` from Task 6. Until then, leave a `// Task 6` hook that returns None; Task 6 adds the test.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: probe framework with HTTP and TCP checks`

### Task 5: Ping and DNS probes

**Files:**
- Create: `crates/sentinel/src/probe/ping.rs`, `probe/dns.rs`
- Test: unit tests in each

**Interfaces:**
- Produces: `ping::check(&PingClient, &PingSpec) -> ProbeResult`, `dns::check(&TokioResolver or a per-spec resolver, &DnsSpec) -> ProbeResult`, and `dns::compare(expected: &[String], got: &[String]) -> Option<String>` (None when OK, else the missing values in the message).

- [ ] **Step 1: Write failing tests:**
  - `ping_loopback_up`: 127.0.0.1. If ICMP is not permitted in the environment, assert the exact permission message from §6 instead of Up. The test passes either way, but must not be a generic error.
  - `ping_permission_error_message`: a unit test of `fn permission_message(io::Error) -> Option<String>`
  - `dns_compare_all_expected_present`, `dns_compare_reports_missing` (message `"expected 10.0.0.5 not in answer: 10.0.0.6"`) and `dns_compare_case_and_trailing_dot_insensitive`
  - `dns_nxdomain_message`: maps the resolver's NXDomain error to `"NXDOMAIN"` (a unit test on `fn describe(ResolveError) -> String`)
  - `#[ignore]` `dns_live_lookup` (needs the internet)
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Ping sends `count` echo requests 200 ms apart:
  - all replied: Up, with the average latency
  - some lost: Warning `"{lost}/{count} packets lost"`
  - none replied: Down `"no reply"`

  DNS uses a custom resolver when `resolver` is set, otherwise the system config. CNAME and MX answers are compared on target names.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: ping and DNS checks`

### Task 6: TLS certificate and domain expiry probes

**Files:**
- Create: `crates/sentinel/src/probe/tls.rs`, `probe/domain.rs`
- Modify: `probe/http.rs` (certificate expiry warning)
- Test: `crates/sentinel/tests/probe_tls.rs`, unit tests in `domain.rs`

**Interfaces:**
- Produces:
  - `tls::fetch_leaf(host, port, sni, timeout) -> Result<CertInfo { not_after: OffsetDateTime, subject: String }, String>`
  - `tls::cert_days_left(&CertInfo, now) -> i64`
  - `tls::check(&TlsSpec, now) -> ProbeResult`
  - `domain::check(&RdapClient, &DomainSpec, now) -> ProbeResult`
  - `RdapClient { http, bootstrap_url: Url }`. It loads `https://data.iana.org/rdap/dns.json` once a day and caches it in memory. Tests inject a wiremock base URL.

- [ ] **Step 1: Write failing tests:**
  - TLS, using an rcgen certificate served on 127.0.0.1 with tokio-rustls:
    - `tls_valid_far_expiry_up`
    - `tls_expiring_warning`: not_after in 5 days, warn 14 → Warning `"certificate expires in 5 days"`
    - `tls_expired_down`: `"certificate expired 2 days ago"`
  - The fetch accepts any chain, because this check is about expiry; trust is checked by `http` with `verify_tls`.
  - `http_https_cert_warning` (extends Task 4): a self-signed localhost server with `verify_tls:false` and a certificate expiring in 3 days gives Warning
  - RDAP against wiremock:
    - `domain_expiration_event_parsed`: the `events[].eventAction == "expiration"` date gives a days-left calculation
    - `domain_expiring_warning`
    - `domain_lookup_failure_is_warning_not_down`: a 500 from RDAP → Warning `"RDAP lookup failed: HTTP 500"`
    - `domain_no_rdap_server_for_tld`: Warning `"no RDAP server for .example"`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: certificate and domain expiry checks`

### Task 7: Incident engine (pure)

**Files:**
- Create: `crates/sentinel/src/incident.rs`
- Test: unit tests in the same file

**Interfaces:**
- Produces:
  - `struct MonitorState { status: Status, since: OffsetDateTime, consecutive_failures: u32, open_incident: Option<i64>, last_check_at: Option<OffsetDateTime> }`, with `MonitorState::new(now)` starting Up and no incident
  - `struct Ctx { retries: u8, in_maintenance: bool, parent_down: bool }`
  - `enum Event { OpenIncident { cause: String, suppressed_by_parent: bool }, ResolveIncident { duration: time::Duration }, Notify(NotifyKind), StatusChanged { from: Status, to: Status } }`
  - `enum NotifyKind { Down { cause }, Recovered { duration }, Warning { message }, WarningCleared }`
  - `fn apply(state: &MonitorState, r: &ProbeResult, now, ctx: &Ctx) -> (MonitorState, Vec<Event>)`
  - `fn wants_fast_retry(state: &MonitorState) -> bool` (true when consecutive_failures > 0 and status is not Down)

- [ ] **Step 1: Write failing tests**, one per rule in §7. Each asserts the exact event list:
  - `down_after_retries_exceeded`: retries 2; the first and second failures give no events, the third gives `[StatusChanged, OpenIncident, Notify(Down)]`
  - `retries_zero_alerts_first_failure`
  - `recovery_reports_duration`: down at t0, up at t0+7m → `ResolveIncident{7m}`, `Notify(Recovered{7m})`
  - `single_success_resets_failure_count`
  - `warning_enter_and_clear_notify_once`: three warnings in a row produce exactly one `Notify(Warning)`
  - `warning_never_opens_incident`
  - `maintenance_suppresses_open_and_notify` (the state stays Up)
  - `still_failing_after_maintenance_opens_incident`
  - `parent_down_opens_suppressed_without_notify`
  - `down_to_warning_resolves_incident`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement `apply` as a pure function.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: incident state machine`

### Task 8: Scheduler, result writer and event bus

**Files:**
- Create: `crates/sentinel/src/scheduler.rs`, `crates/sentinel/src/writer.rs`, `crates/sentinel/src/events.rs`, `crates/sentinel/src/db/state.rs`, `db/incidents.rs`, `db/results.rs`, `db/maintenance.rs`
- Modify: `lib.rs` (`run` starts the scheduler and writer)
- Test: `crates/sentinel/tests/scheduler.rs` (uses a `FakeProber`)

**Interfaces:**
- Consumes: `Prober` (Task 4), `incident::apply` (Task 7), `db::monitors` (Task 3)
- Produces:
  - `events::Bus`, wrapping `broadcast::Sender<LiveEvent>`, where `enum LiveEvent { MonitorStatus{id,status,since}, CheckResult{id,ts,status,latency_ms}, IncidentOpened{..}, IncidentResolved{..} }`
  - `scheduler::Handle`, with methods `reload(id)`, `remove(id)`, `check_now(id) -> ProbeResult`
  - `scheduler::spawn<P: Prober>(db, prober: Arc<P>, bus, notify_tx: mpsc::Sender<NotifyJob>, cfg: SchedulerCfg { max_in_flight: 64 }) -> Handle`
  - `fn process_result(db, bus, notify_tx, monitor: &Monitor, r: ProbeResult, now)`: the single path for server-run, push and agent results. It writes through the writer, loads the state, computes Ctx (maintenance, parent status), applies the engine, persists state, incidents and events, and publishes.
  - `writer::Writer::push(row)`: bounded at 10,000; batches ≤ 1 s or 200 rows; drops the oldest when full, with a `warn!`
  - `struct NotifyJob { monitor_id, incident_id: Option<i64>, kind: NotifyKind, suppressed_children: Vec<i64>, at }`
  - `db::maintenance::active_for(monitor_id, now) -> bool` (Task 12 adds the CRUD)

- [ ] **Step 1: Write failing tests**, using `#[tokio::test(start_paused = true)]` and a `FakeProber` whose result each monitor's test script controls:
  - `first_check_jittered_within_interval`: 100 monitors at 60 s; every first check lands within [0, 60 s), and no second has more than 10 checks
  - `fast_retry_after_failure`: interval 300, retry 20, retries 2; the down result at t, then probes at t+20 and t+40, then Down at t+40
  - `restart_mid_outage_no_realert_then_recovers` (Review Focus 1): go Down (1 notify job), drop the scheduler, spawn a new one on the same DB, the prober returns Up → exactly one more job, `Recovered` with a duration from the original start
  - `edit_mid_outage_keeps_incident` (Review Focus 2): Down, update retries and interval, `reload` → the same open incident id and the new interval in effect
  - `delete_with_open_incident_cascades`
  - `hung_probes_do_not_starve_others` (Review Focus 4): 500 monitors, 50 of whose fake probes sleep forever, timeout 5 s, max_in_flight 64 → all 450 healthy monitors have a result within interval + 10 s
  - `paused_monitor_not_checked`
  - `bus_publishes_status_change`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Each monitor task loops: sleep → acquire semaphore → `prober.probe` (the timeout is already inside the prober; also wrap it in `timeout_s + 2s` as a backstop) → `process_result` → choose the next delay by `wants_fast_retry`. Commands come in on an `mpsc`; reload aborts and respawns only that monitor's task.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: scheduler, batched result writer and live event bus`

### Task 9: Notifier and channels

**Files:**
- Create: `crates/sentinel/src/notify/mod.rs` (dispatcher, batching, retries), `notify/render.rs`, `notify/email.rs`, `webhook.rs`, `ntfy.rs`, `slack.rs`, `discord.rs`, `telegram.rs`, `crates/sentinel/src/db/channels.rs`
- Test: `crates/sentinel/tests/notify.rs`, unit tests in `render.rs`

**Interfaces:**
- Consumes: `NotifyJob` (Task 8)
- Produces:
  - `enum ChannelConfig`, serde `tag="kind"`, with fields as in §8: `Email`, `Webhook`, `Ntfy`, `Slack`, `Discord`, `Telegram { bot_token, chat_id, api_base: Option<Url> }` (api_base exists for tests)
  - `struct Message { title: String, body: String, status: NotifyKindTag, link: Option<Url>, monitor_name, target, items: Vec<MessageItem> }`. A digest has several items.
  - `render::message(jobs: &[ResolvedJob], base_url: Option<&Url>) -> Message`. `ResolvedJob` carries the job plus the monitor name, the target (URL, host or name per kind), and the suppressed children's names.
  - `trait Deliver { fn send(&self, cfg: &ChannelConfig, msg: &Message) -> impl Future<Output = Result<(), String>> + Send; }` with `RealDeliver`
  - `notify::spawn(db, deliver, rx, base_url_fn, batch_window) -> JoinHandle`
  - `notify::send_test(db, deliver, channel_id) -> Result<(), String>`
  - The documented webhook payload: `{"event":"down|recovered|warning|warning_cleared","monitor":{"id","name","target","group"},"message","started_at","duration_s","incident_url","suppressed_children":[names]}`. A digest is `{"event":"digest","items":[...]}`.

- [ ] **Step 1: Write failing tests:**
  - render:
    - `render_down`: the title is `"DOWN: Plex"`, and the body contains the target, the cause, the start time and the incident link
    - `render_recovered_duration_human`: 3,725 s gives `"1h 2m"`
    - `render_parent_with_suppressed`: the body contains `"plus 12 dependent monitors"`
    - `render_digest_lists_all`
  - delivery, with wiremock:
    - `webhook_payload_shape`: assert the exact JSON
    - `ntfy_priority_5_for_down` (header `Priority: 5`)
    - `slack_and_discord_post_json`
    - `telegram_uses_api_base`
    - `email_via_stub_transport`: use lettre's stub or file transport behind `Deliver`, or a minimal local SMTP sink
  - routing:
    - `routes_to_applies_to_all_plus_linked`
    - `alerts_off_sends_nothing`: a monitor with `alerts_enabled=false` goes Down and recovers → zero requests on any channel. The incident still opens and resolves, and its timeline has one `note` event whose detail contains `"alerts are off"`.
    - `silent_parent_still_suppresses_children`: the parent (alerts off) and 3 children (alerts on) all go down → zero requests, and every child incident has `suppressed_by_parent = true`. The parent recovers while one child is still down → exactly one Down message for that child.
    - `disabled_channel_skipped`
  - batching, with paused time:
    - `batch_window_combines_into_digest`: 3 jobs inside 10 s → one request
    - `parent_child_race_single_message` (Review Focus 3): the child's job arrives first with no suppression, then the parent's job lists the child → one message with the parent and its child count. A child job already covered by a parent job in the same batch is dropped.
    - `batch_window_zero_sends_immediately`
  - failure handling (Review Focus 5):
    - `failure_recorded_on_timeline`: the webhook returns 500 three times → an incident event `notify_failed` whose detail contains `"HTTP 500"`, while a second healthy channel still got its message
    - `retries_with_backoff` (2 s, 10 s)
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Each channel's delivery runs in its own task so one slow channel never delays the others.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: notifications with batching, retries and six channel kinds`

### Task 10: Users, sessions, API tokens and the error shape

**Files:**
- Create: `crates/sentinel/src/api/error.rs`, `api/auth.rs`, `api/users.rs`, `crates/sentinel/src/db/users.rs`
- Test: `crates/sentinel/tests/api_auth.rs`

**Interfaces:**
- Produces:
  - `ApiError { status, code: &'static str, message: String, fields: Option<FieldErrors> }`, implementing `IntoResponse` with the §9 shape. Constructors: `not_found`, `forbidden`, `unauthorized`, `conflict`, `validation(FieldErrors)`, `internal(anyhow)` (logs the details and returns a generic message).
  - Extractors:
    - `CurrentUser { id, username, role }` (from the cookie or a Bearer `stl_` token)
    - `AdminUser` (403 `forbidden` otherwise)
  - The CSRF check runs inside the extractor for cookie-authenticated non-GET requests.
  - Routes:
    - `POST /api/v1/setup`, `POST /api/v1/auth/login`, `POST /api/v1/auth/logout`, `GET /api/v1/auth/me`
    - `GET/POST/PATCH/DELETE /api/v1/users`
    - `GET/POST/DELETE /api/v1/tokens` (POST returns the plain token once)
  - `GET /api/v1/setup` returns `{"needed": bool}`

- [ ] **Step 1: Write failing tests:**
  - setup:
    - `setup_once_then_409`
    - `setup_needed_flag`
  - login:
    - `login_sets_httponly_samesite_cookie`
    - `wrong_password_401_generic`: the message doesn't reveal whether the user exists
    - `login_rate_limited_after_10_failures`: the 11th attempt gives 429 `rate_limited`
  - sessions and tokens:
    - `session_slides_expiry`
    - `bearer_token_auth_and_last_used`
    - `token_shown_once_hash_stored` (the DB has no plain token)
  - roles and CSRF:
    - `viewer_cannot_mutate_403`
    - `csrf_foreign_origin_rejected`: cookie auth plus `Origin: https://evil.example` on a POST → 403 `bad_origin`, and the handler did not run (assert nothing changed)
    - `bearer_ignores_origin`
  - errors:
    - `error_shape`: an unknown route under `/api/v1` gives 404 `{"error":{"code":"not_found",...}}`
    - `cannot_delete_last_admin`: 409
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement:
  - argon2id with library defaults
  - session and API tokens: 32 random bytes, base64url, prefixed (`stl_` for API tokens), stored as SHA-256
  - rate limiter: an in-memory map of IP → failure timestamps
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: users, sessions, API tokens and one API error shape`

### Task 11: Monitors and incidents API, SSE stream

**Files:**
- Create: `crates/sentinel/src/api/monitors.rs`, `api/incidents.rs`, `api/live.rs`
- Test: `crates/sentinel/tests/api_monitors.rs`, `tests/api_incidents.rs`

**Interfaces:**
- Consumes: the scheduler `Handle` (Task 8), `db::monitors` (Task 3), `events::Bus`
- Produces:
  - monitors:
    - `GET /api/v1/monitors?status=&group=&kind=&q=`: each item includes the current status, `since`, `last_check_at`, `last_latency_ms` and `last_message`
    - `POST /api/v1/monitors`
    - `GET/PATCH/DELETE /api/v1/monitors/{id}`
    - `POST /api/v1/monitors/{id}/pause|resume|check-now`
    - `GET /api/v1/monitors/{id}/results?from&to&limit` (raw results; Task 14 adds the rollup fallback)
  - incidents:
    - `GET /api/v1/incidents?open=&monitor_id=&from&to`
    - `GET /api/v1/incidents/{id}`: incident, monitor summary, timeline events, the last 20 results, the parent's status and the dependent monitors' statuses
    - `POST /api/v1/incidents/{id}/acknowledge` and `/notes {text}`
  - live: `GET /api/v1/events` (SSE). `check_result` is throttled to one per monitor per 5 s.

- [ ] **Step 1: Write failing tests:**
  - monitors:
    - `create_validates_with_fields`: 422 with `fields.interval_s`
    - `create_starts_checking`: TestApp plus a local HTTP target → status Up within a few seconds, using real time with a 20 s interval and `check-now`
    - `list_filters_by_status_group_q`
    - `pause_stops_checks`
    - `push_token_returned_for_push_kind_only`
    - `viewer_sees_monitors`
  - incidents:
    - `incident_detail_has_timeline_and_context`
    - `ack_records_user_and_event`
    - `note_requires_text`
  - live: `sse_receives_status_change`: subscribe, flip the target to 500 with retries 0, then `check-now` → a `monitor_status` event with `down`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: monitors and incidents API with a live event stream`

### Task 12: Channels, maintenance windows and settings API

**Files:**
- Create: `crates/sentinel/src/api/channels.rs`, `api/maintenance.rs`, `api/settings.rs`, `crates/sentinel/src/db/settings.rs`
- Modify: `db/maintenance.rs` (CRUD)
- Test: `crates/sentinel/tests/api_config.rs`

**Interfaces:**
- Produces:
  - channels: `GET/POST/PATCH/DELETE /api/v1/channels` and `POST /api/v1/channels/{id}/test` → `{"ok":true}` or 502 `{"error":{"code":"delivery_failed","message":"<verbatim>"}}`. Secrets (`password`, `bot_token`, `token`, and the URLs of webhook, slack and discord) are returned masked as `"••••"` to every caller. A PATCH that sends `"••••"` back keeps the stored value.
  - maintenance: `GET/POST/PATCH/DELETE /api/v1/maintenance`. `ends_at` must be after `starts_at`, and there must be at least one monitor.
  - settings: `GET/PATCH /api/v1/settings`, with the keys `base_url`, `notify.batch_window_s`, `retention.raw_days`, `retention.hourly_days`, `backup.keep`, `watchdog.url` and `watchdog.interval_s`, each with a typed default. `settings::get_typed<T>(db, key) -> T` is resolved on every use and never cached at construction.

- [ ] **Step 1: Write failing tests:**
  - channels:
    - `channel_secrets_masked`
    - `patch_with_mask_keeps_secret`
    - `test_endpoint_returns_delivery_error` (wiremock 500)
  - maintenance:
    - `maintenance_validation`
    - `maintenance_suppresses_alerts_end_to_end`: a window covering the monitor, the target fails → no incident; after the window ends → an incident
  - settings:
    - `settings_typed_defaults`
    - `settings_reject_bad_type`
    - `base_url_change_used_by_next_notification`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: channels, maintenance windows and settings API`

### Task 13: Push monitors and agent protocol (server side)

**Files:**
- Modify: `crates/sentinel-proto/src/lib.rs`
- Create: `crates/sentinel/src/api/push.rs`, `api/agents.rs`, `crates/sentinel/src/db/agents.rs`, `crates/sentinel/src/deadline.rs`
- Test: `crates/sentinel/tests/push_agent.rs`, a unit test of serde round-trips in proto

**Interfaces:**
- Produces:
  - in `sentinel-proto`, the types `AgentConfig`, `AgentCheck`, `Report`, `AgentCheckResult`, `HostMetrics { cpu_pct, load: [f32;3], mem_used, mem_total, disks: Vec<Disk>, net: Vec<NetIf>, containers: Vec<Container> }`, `ReportResponse { accepted: u32, rejected: u32 }`, with fields exactly as in §10; `PROTOCOL_VERSION: u32 = 1`
  - `GET|POST /api/push/{token}`
  - agents:
    - `GET/POST/PATCH/DELETE /api/v1/agents`: POST returns the `sta_` token once and creates the `agent`-kind monitor
    - `GET /api/agent/v1/config`
    - `POST /api/agent/v1/report`
    - Both of the last two require `X-Sentinel-Protocol: 1`, else 400 `unsupported_protocol`.
  - `deadline::spawn(db, ...)`: every 5 s, finds push monitors overdue by `interval_s + grace_s` and agent monitors overdue by `3 × report_interval_s`, and feeds a Down result through `process_result` with `"no push received for {dur}"` or `"agent silent for {dur}"`

- [ ] **Step 1: Write failing tests:**
  - proto: `proto_roundtrip`
  - push:
    - `push_marks_up`
    - `push_status_down_with_msg`
    - `push_unknown_token_404`
    - `push_overdue_goes_down`: paused time, interval 60 and grace 60 → Down at about 120 s with the message
  - agent auth and config:
    - `agent_token_shown_once`
    - `agent_config_lists_assigned_checks_only`
    - `agent_wrong_token_401`
  - agent reports:
    - `agent_report_drives_incidents`
    - `agent_report_rejects_unassigned_monitor_counts_it`
    - `agent_old_results_over_24h_ignored`
    - `late_result_stored_but_not_older_than_last_check`
    - `agent_report_updates_last_seen_version_os`
  - silence: `agent_silent_goes_down`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Agent-run monitors are excluded from the scheduler (`list_active_server_run`).
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: push monitors and the agent protocol`

### Task 14: Retention, rollups, uptime and reports

**Files:**
- Create: `crates/sentinel/src/retention.rs`, `crates/sentinel/src/uptime.rs`, `crates/sentinel/src/api/reports.rs`, `db/rollups.rs`
- Modify: `api/monitors.rs` (an `uptime` endpoint; results fall back to rollups beyond raw retention)
- Test: unit tests in `uptime.rs`, `crates/sentinel/tests/retention_reports.rs`

**Interfaces:**
- Produces:
  - `uptime::downtime(incidents: &[(start, Option<end>)], maint: &[(start,end)], window: (start,end)) -> Duration`, which merges overlaps
  - `uptime::percent(downtime, window) -> f64`
  - `retention::run_once(db, now)`: rolls up every completed hour with no row yet (with p95 computed from raw by nearest-rank), rolls up every completed UTC day from raw, and deletes raw older than `raw_days` and hourly older than `hourly_days`. It is idempotent.
  - `retention::spawn` runs hourly at :05.
  - `GET /api/v1/monitors/{id}/uptime?days=1,7,30,90` → `{ "1": 99.98, ... }`
  - `GET /api/v1/reports/uptime?from&to&monitor_ids=&group=` → rows of `{ monitor_id, name, group, uptime_pct, downtime_s, incidents, longest_outage_s, latency_avg_ms, latency_p95_ms, sla_target, sla_met }`. With `Accept: text/csv` or `?format=csv` it returns CSV with the same columns and a header row.

- [ ] **Step 1: Write failing tests:**
  - downtime and uptime:
    - `downtime_clips_to_window`
    - `downtime_merges_overlapping_incidents`
    - `downtime_excludes_maintenance_overlap`
    - `open_incident_counts_until_window_end`
    - `percent_full_window_down_is_zero`
  - rollups:
    - `rollup_hour_counts_and_p95`: 100 results with latencies 1..=100 → p95 95, avg 50 (integer ms, truncated), max 100
    - `rollup_idempotent`
    - `prune_respects_settings`
  - reports:
    - `report_csv_header_and_rows`
    - `report_sla_met_flag`
    - `results_endpoint_falls_back_to_hourly`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Prune in batches of 10,000 rows so a large delete never blocks writers for long.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: rollups, retention, uptime and SLA reports`

### Task 15: Status pages

**Files:**
- Create: `crates/sentinel/src/api/status_pages.rs`, `db/status_pages.rs`
- Test: `crates/sentinel/tests/status_pages.rs`

**Interfaces:**
- Consumes: `uptime::*` (Task 14)
- Produces:
  - admin: `GET/POST/PATCH/DELETE /api/v1/status-pages`. The slug must match `^[a-z0-9][a-z0-9-]{1,48}$` and be unique; `api`, `admin`, `login` and `setup` are reserved.
  - public: `GET /api/public/status/{slug}` → `{ title, description, overall: "operational"|"degraded"|"outage", monitors: [{ display_name, status, uptime_90d: [ {date, pct|null} ×90 ] }], incidents: [{ display_name, started_at }] }`. It is cached 30 s in memory and leaks no targets, ids or messages.

- [ ] **Step 1: Write failing tests:**
  - `public_page_no_auth`
  - `public_page_hides_targets_and_messages`: assert the serialized body contains neither the monitor URL nor the error text
  - `overall_status_rules`: any Down gives outage; any Warning gives degraded
  - `uptime_bars_90_entries_null_before_monitor_existed`
  - `reserved_slug_rejected`
  - `cache_30s` (paused time)
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: public status pages`

### Task 16: Backups, restore and watchdog

**Files:**
- Create: `crates/sentinel/src/backup.rs`, `crates/sentinel/src/watchdog.rs`, `crates/sentinel/src/api/backups.rs`
- Modify: `main.rs` (a `restore <file>` subcommand)
- Test: `crates/sentinel/tests/backup.rs`, unit tests in `watchdog.rs`

**Interfaces:**
- Produces:
  - `backup::create(db, dir, now) -> Result<PathBuf>`: `VACUUM INTO` a temp name, renamed on success, then the oldest pruned to `backup.keep`
  - `backup::spawn` runs nightly at 03:00 local time
  - API (admin only):
    - `GET /api/v1/backups` lists `{ name, size, created_at }`
    - `POST /api/v1/backups` creates one now
    - `GET /api/v1/backups/{name}` downloads it; the name must match the backup pattern, so no path traversal
  - `sentinel restore <file> [--data-dir]`: refuses while the server is running (it takes an exclusive lock on `{data}/sentinel.lock`, which the server holds while running), checks that `_sqlx_migrations` exists and that its max version is ≤ this binary's, renames the current file to `sentinel.db.pre-restore`, copies the backup in, and prints what it did
  - `watchdog::spawn(db, scheduler_health: Arc<AtomicI64 /*last completed check ms*/>)`: pings `watchdog.url` every `watchdog.interval_s` while healthy per §12, and logs failures without retrying hard

- [ ] **Step 1: Write failing tests:**
  - backups:
    - `backup_is_valid_db_with_data`: open the backup file with `Db::open` and see the monitors
    - `backup_keep_prunes_oldest`
    - `download_rejects_traversal`: `..%2Fsentinel.db` gives 404
  - restore:
    - `restore_round_trip`: back up, change data, restore, and the data is back
    - `restore_refuses_while_locked`
    - `restore_refuses_non_sentinel_file`
  - watchdog:
    - `watchdog_pings_when_healthy` (wiremock, paused time)
    - `watchdog_silent_when_scheduler_stalled`
    - `watchdog_off_when_unset`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the gate. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: backups, offline restore and outbound watchdog`

### Task 17: Container, end-to-end smoke test and docs

**Files:**
- Create: `Dockerfile` (multi-stage: `rust:1` builder producing a static musl binary → a minimal runtime; non-root uid 10001; `VOLUME /data`; `EXPOSE 3000`; `HEALTHCHECK` on `/healthz`), `compose.yaml` (one service, a `./data:/data` volume, a comment on `cap_add: [NET_RAW]` as the ping fallback), `.dockerignore`
- Create: `crates/sentinel/tests/e2e.rs`, `docs/api.md` (resource list, error shape, push and agent protocol, webhook payload)
- Modify: `README.md` (what Sentinel is now, quick start with compose, ping permissions, backups, watchdog), `.github/workflows/ci.yml` (a job that also builds the Docker image, without pushing)

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Write the failing test** `e2e_outage_to_webhook`, which starts the real `sentinel::run` on a temp data dir and then:
  1. setup admin, log in, create a webhook channel (wiremock, `applies_to_all`)
  2. create an HTTP monitor on a local target (interval 20, retries 1)
  3. make the target return 503, then wait for the webhook `down` (≤ 60 s real time)
  4. restore the target, then wait for `recovered` with `duration_s > 0`
  5. check the incident detail has an `opened`, a `notified` and a `resolved` event
  6. check `GET /api/public/status/{slug}` reflects it
- [ ] **Step 2:** Run it. It passes as soon as every earlier task is done. If it fails, fix the integration bug in the owning module with its own test.
- [ ] **Step 3:** Write the Dockerfile and compose file. Verify `docker build .` succeeds and `docker run` responds on `/healthz`, and that a ping monitor to the container's gateway is Up under default Docker settings. Record the result in the README's ping section.
- [ ] **Step 4:** Write the docs.
- [ ] **Step 5:** Run the gate. Expected: PASS.
- [ ] **Step 6: Commit:** `chore: container image, end-to-end test and docs`

---

## After this plan

- The UI waits on `docs/superpowers/plans/2026-12-06-ui-design-mockups.md` and the owner's approval of the mockups. The UI implementation plan is written after that.
- The agent waits on a name and its own repo (spec §14).
