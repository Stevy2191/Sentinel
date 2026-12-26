# Architecture (developer notes)

What runs today, on the `v2` branch. The full design, with the parts of
later phases, is under "Architecture" in `v2/docs/plan.md`.

## The big picture

```mermaid
flowchart LR
    browser["Browser or script"] -->|"/api/v2, web UI"| api
    subgraph server["sentinel-server (one process)"]
        api["api: axum router"] --> services["Services: hosts, folders, rules, roles, ..."]
        api -.->|"reload, Check now"| sched
        sched["scheduler"] --> probes["probes"]
        probes -->|"CheckResult"| ingest["ingest: one worker"]
        sweep["stale sweep"] --> judge
        ingest --> judge["Judge + state engine"]
    end
    probes <-->|"ICMP, TCP, HTTP, TLS, DNS, RDAP"| net["Monitored network"]
    services --> db[("PostgreSQL 16 + TimescaleDB")]
    db -->|"what to check, every 5 s"| sched
    judge -->|"state, problems"| db
    ingest -->|"values, by COPY"| db
```

- **One server process and one database.** No queue, no cache service, no
  remote pollers. Inside the process, tokio tasks talk over channels.
- **The database is the truth.** What the process holds in memory (the
  check plan, the rules evaluator, series ids, latest values) can be
  rebuilt from it, so a restart loses at most results still in the queue
  and about a second of measured values.
- **Only the state engine decides what is a problem.** Probes give a
  verdict on one result; whether that opens a problem is decided in one
  place for every kind of check.

## Crates

```mermaid
flowchart TD
    server[sentinel-server] --> store[sentinel-store]
    server --> probes[sentinel-probes]
    server --> snmp[sentinel-snmp]
    server --> state[sentinel-state]
    server --> core[sentinel-core]
    agent[sentinel-agent] --> core
    agent --> winapi[sentinel-winapi]
```

| Crate | Job | Must not |
| --- | --- | --- |
| `sentinel-core` | Types that cross the wire between server and agent, and the signed envelope they travel in ([agent.md](agent.md)); `Health`, `VERSION` | Depend on anything heavy: the agent carries it |
| `sentinel-state` | States, thresholds, soft and hard, flapping, stale ([state-engine.md](state-engine.md)) | Do I/O or read the clock. Callers pass the time in |
| `sentinel-probes` | Measures: ping, TCP, HTTP, certificates, DNS, domain expiry ([probes.md](probes.md)) | Know about hosts, services, settings or states |
| `sentinel-snmp` | Asks network devices over SNMP ([snmp.md](snmp.md)) | Change a device; know about hosts, settings or states |
| `sentinel-notify` | Sends one message through one channel: Teams, Webex, ntfy, SMS gateway, webhook ([alert-channels.md](alert-channels.md)) | Know about problems, people or the queue, or retry |
| `sentinel-nagios` | Reads Nagios configuration files ([nagios-import.md](nagios-import.md)) | Know what Sentinel has for a check, or touch the database |
| `sentinel-tickets` | Opens, changes and reads tickets in another system: Zoho Desk ([ticketing.md](ticketing.md)) | Decide which problem gets a ticket |
| `sentinel-store` | The pool, the migrations and the SQL ([database.md](database.md)) | Decide things. Checks and permissions belong to the server |
| `sentinel-server` | Everything else: API, accounts, inventory, scheduler, ingest, judging | |
| `sentinel-agent` | The agent: builds for Linux and Windows, and measures itself so far ([notes](agent.md)) | |
| `sentinel-winapi` | Windows calls without a safe wrapper, for the agent; the only crate that may use `unsafe` | |
| `sentinel-loadtest` | Load test tool for test servers ([load-test.md](load-test.md)) | Ship in a release image or point at production |

The library crates do not depend on each other, with one exception:
`sentinel-tickets` sends its requests through `sentinel-notify`. A module of
`sentinel-server` becomes a crate only when it has grown enough to earn it
(phase 1 plan, "Decisions for this phase").

## Inside `sentinel-server`

Requests go through three layers. Keep each one to its own job:

| Layer | Where | Does |
| --- | --- | --- |
| Handler | `src/api/*.rs` | Reads the request, checks the permission (`Caller`), calls a service, maps its error to `ApiError`. No SQL |
| Service | `src/hosts.rs`, `services.rs`, `folders/`, `rules.rs`, `roles.rs`, ... | Validates, filters by the caller's `Scope`, runs the transaction, records the change with `audit::record_change` |
| Store | `sentinel-store/src/*.rs` | One function per query, on a connection the caller passes in, so several can share a transaction |

Other modules:

| Module | Job |
| --- | --- |
| `main.rs` | Startup order, the background tasks, the command-line commands |
| `config`, `settings`, `secrets` | Environment, stored settings, the key ring ([configuration.md](configuration.md)) |
| `access` | Permissions, grants and `Scope` ([roles.md](roles.md)) |
| `accounts/`, `setup`, `api_tokens`, `mail` | Signing in and everything around it |
| `scheduler`, `probes`, `ingest`, `retention` | The monitoring path (below) |
| `markdown`, `web` | Sanitized notes; serving the built web UI |

## The life of a check result

What happens when `web-01`'s website check fails:

1. **Plan.** The scheduler has read every enabled host and service from
   the database, resolved each one's `check.*` settings (host > rule >
   folder > global default) and planned the next run
   ([scheduler.md](scheduler.md)).
2. **Run.** When the check is due it takes a slot from its protocol's pool
   (ICMP, TCP, HTTP, DNS) and the scheduler calls the `Probe` for its kind.
3. **Measure.** The probe adapter (`crate::probes`) reads the service's
   `params`, and `sentinel-probes` does the network work and returns a
   report: the facts, no opinion.
4. **Judge the result.** The adapter compares the report with the params
   and returns a `ProbeOutput`: a state, one line of output and measured
   values.
5. **Queue.** The scheduler wraps it in a `CheckResult` and calls
   `Ingest::submit_wait`. When the queue (10,000) is full it waits, and
   that is the back-pressure.
6. **Step the engine.** The one ingest worker opens a transaction, locks
   the host row, drops the result if the host is not enabled, loads the
   stored status and the open problem, and calls `sentinel_state::step`
   ([ingest.md](ingest.md)).
7. **Store.** The engine's events open, update or close the row in
   `problems`; the new status goes to `check_status`; the transaction
   commits.
8. **Write the values.** Measured values are buffered and written with
   `COPY` every second or every 5,000 rows ([metrics.md](metrics.md)).

The scheduler learns only whether the run passed, to decide between the
retry interval and the normal one. It never reads the engine's state.

A slow database slows judging, which fills the queue, which holds probe
slots, which shows up as poll lag. `Scheduler::stats` and `Ingest::stats`
count each step, so the lag can be traced to its cause.

## Startup and background tasks

`main.rs` refuses to listen until everything a request needs is ready: the
environment, the secret key, the database and its migrations, the key
check, first values for settings. The details are in
[configuration.md](configuration.md) and [database.md](database.md). Then:

| Task | Started by | How often |
| --- | --- | --- |
| Hourly upkeep: retention policies; ended sessions, passkey challenges and email links | `main.rs` | At start, then hourly |
| Ingest worker | `Ingest::start` | Always |
| Stale sweep: checks that went quiet | `ingest::spawn_stale_sweep` | Every minute |
| Live updates: listens for changes and tells open tabs | `live::Live::listen` | Always |
| Scheduler | `Scheduler::start` | Always; reloads every 5 s |
| Trigger evaluator | `triggers::spawn_evaluator` | Every 30 s |
| Self-monitoring sampler: Sentinel's own metrics on host "sentinel" ([self-monitoring.md](self-monitoring.md)) | `health::spawn_sampler` | Every minute |
| One task per running check | The scheduler | As due |

TimescaleDB runs its own jobs in the database: compression, aggregate
refresh and dropping old chunks.

## How a change takes effect

No restart and no "activate changes" step:

| Change | Takes effect |
| --- | --- |
| A service | At once: the handler calls `Scheduler::reload` |
| A host, folder, tag, label, host group or rule | Within 5 s, when the scheduler and the judge reload |
| A server setting | On next use (`Settings::get` reads it each time); concurrency limits at the next scheduler reload |
| `retention.*` | Within the hour |
| Someone's roles or scope | Their next request; their sessions also end |
| An environment variable | On restart, and a stored setting wins over it |

## Rules that hold everywhere

- **Every configuration change is recorded** in the same transaction, with
  before and after ([audit-log.md](audit-log.md)).
- **Out of scope is "not found"**, never "forbidden", so nobody learns
  what exists elsewhere ([roles.md](roles.md)).
- **Configuration and state live in different tables.** Saving a host
  never touches what the engine knows about it, and the engine never
  writes configuration (#33).
- **Text from devices is untrusted.** It goes through `tcp::printable`
  before it reaches an output line.
- **Secrets are sealed** before they reach the database, bound to where
  they are stored, and never returned by the API.
- `unsafe` is forbidden in the workspace, and clippy warnings fail CI.

## Where does my change go?

| You want to add | Look at |
| --- | --- |
| A kind of check | [adding-a-probe.md](adding-a-probe.md) |
| An API endpoint | "Adding an endpoint" in [api.md](api.md) |
| A table or column | [database.md](database.md), then [data-model.md](data-model.md) |
| A server setting or environment variable | [configuration.md](configuration.md) |
| A setting folders, rules and hosts can override | `INHERITED` in [folders.md](folders.md), and a rule set in [rules.md](rules.md) |
| A permission | `access::PERMISSIONS`, [roles.md](roles.md) |
| A state, or a rule about when problems open | `sentinel-state`, [state-engine.md](state-engine.md) |

## Not here yet

- **Phase 1:** trigger expressions (D9), the System health data (D10),
  most of the web app's pages (E2 to E10; the shell and Help are in
  [web.md](web.md)).
- **Later phases:** alerting (2), SNMP (3), discovery and maps (4), the
  agent (5), flows (6), syslog and traps (7).
