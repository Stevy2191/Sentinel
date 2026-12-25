# Self-monitoring and System health (developer notes, D10)

Sentinel watches itself the same way it watches everything else: its
numbers are metrics on a host, and triggers on that host open problems.

## The "sentinel" host

`health::system_host` finds the host remembered in the setting
`system.host_id`, or creates it on first run: name `sentinel` (or
`sentinel-server` if taken), top folder, `check_mode = 'self'`, a service
of kind `self` for each `Part`, plus the `DEFAULT_TRIGGERS`.
Migration 0027 gave servers from before it the same. The creation is audited as the system actor.
If someone removes the host, the setting stays and it is **not** brought
back; deleting the setting brings it back at the next start.

## Its state

With every sample, `health::report` judges the host (`UP`: it is running)
and each part's service from the same `Component` the System health page
shows: `ok` is OK, `slow` and `failing` WARNING, `down` and `late` CRITICAL,
`off` UNKNOWN (backups that are turned off: OK). It calls
`Judge::result` itself instead of going through ingest, so a full queue
cannot hide that it is full. States confirm over `check.max_attempts`
samples and open problems like any check.

- A service's `params.part` says which part it is, so it can be renamed.
  Removed, paused and disabled ones are skipped; removed ones stay removed.
- `self` is refused on any other host and for new services
  (`hosts.rs`, `services.rs`); a clone of the host gets `none`.
- If the reports stop, the stale sweep turns the services UNKNOWN after 3
  minutes (`ingest::floored` holds the interval at `SAMPLE_EVERY` or more).
- `HostStatus.is_sentinel` marks the row in the lists.
- A new part: add it to `Part`, `components`, and a migration that inserts
  its service.

## The sampler

`health::spawn_sampler` (every 60 s, started only when checks run, so the
demo database with `SENTINEL_CHECKS=off` gets no extra host) calls
`health::sample`, which writes gauges straight to the metrics store (not
through ingest, so a full queue cannot silence its own alarm):

| Metric | Source |
| --- | --- |
| `checks_per_second` | `SchedulerStats.started` delta over the last minute |
| `poll_lag_p95_ms` | `SchedulerStats.lag_p95_ms` |
| `results_per_minute` | `IngestStats.accepted` delta |
| `ingest_queue_pct` | `IngestStats.queued / capacity` |
| `db_size_bytes` | `pg_database_size` |
| `db_cache_hit_pct` | `pg_stat_database` blocks hit / (hit + read), since the statistics were reset |
| `cpu_pct` | `/proc/stat` busy share since the last sample (iowait counts as idle) |
| `load_1m` | `/proc/loadavg` |
| `memory_pct` | `/proc/meminfo`, total minus available |
| `disk_used_pct`, `disk_free_bytes` | `statvfs` of `/` and the secrets folder (`machine::watch_dir`), whichever is fuller; same percentage as `df` |

The last four rows are `machine.rs`. `/proc` is the whole machine's, also in
a container, and `/` in a container is on Docker's data disk, where the
Compose file's database volume is too.

The rates and the database growth (today's size against the sample about
a day ago, once 20 h of history exist) are kept in memory for the page.

Default triggers (users can edit or remove them like any other):

| Trigger | Expression | Recovery | Severity |
| --- | --- | --- | --- |
| Checks running late | `avg(poll_lag_p95_ms, 5m) > 30000` | `< 10000` | High |
| Result queue filling up | `avg(ingest_queue_pct, 5m) > 80` | `< 50` | High |
| Database short of memory | `avg(db_cache_hit_pct, 1h) < 90` | `> 95` | Warning |
| Server disk filling up | `avg(disk_used_pct, 5m) > 80` | `< 78` | Warning |
| Server disk almost full | `avg(disk_used_pct, 5m) > 90` | `< 88` | High |
| Server disk full within a week | `trendline(disk_used_pct, 3d, 7d) > 100`, with 2 days of samples | `< 95` | High |
| Server memory almost full | `avg(memory_pct, 10m) > 90` | `< 85` | Warning |
| Server CPU busy | `avg(cpu_pct, 10m) > 90` | `< 80` | Warning |

Migrations 0030 (disk and memory) and 0064 (CPU) gave the `Server` ones to
servers from before them; a test checks that they and `DEFAULT_TRIGGERS` agree.

A unit test checks that each default parses and reads only metrics the
sampler records.

## `GET /api/v2/system/health`

`/history` beside it has `cpu_pct`, `memory_pct` and `disk_used_pct` for the
last 24 hours, for the page's small lines.

Needs `settings.manage`. `health::snapshot` returns version, uptime, the
host id, rates, poll lag (p50, p95, p99, max), the result queue
(`intake`), counts (enabled hosts, services, triggers), one
`Component` per part (`ok`, `slow`, `down`, `off`; the state functions are
pure and unit tested) and storage (database and metrics sizes, growth per
day, cache hit). Database numbers come from `sentinel_store::health`.

| Part | Slow when |
| --- | --- |
| Scheduler | poll lag p95 over 10 s; `off` with `SENTINEL_CHECKS=off` |
| Result intake | queue 80 % full or results refused in the last minute |
| Trigger evaluator | no run for 90 s (the evaluator calls `health::triggers_ran`) |
| Database | cache hit under 90 %; `down` when it cannot be read |

The page (E9) also shows parts that arrive later (SNMP poller pool, trap
and syslog receiver, flow collector, notification sender): add a
`Component` for each in its phase.

Tests: `health.rs` unit tests; `tests/health.rs` (host, services and
triggers made once, states judged, gone quiet, paused and renamed parts, samples recorded and readable by triggers, the endpoint, permission,
a removed host stays removed).

## The heartbeat to the outside (P2-D12)

`heartbeat::spawn` asks for the address in `heartbeat.url` (a secret
setting) with a GET every minute. It does not when a part stands still:

- the scheduler has not reloaded its plan since the last minute (it does
  every 5 s),
- no trigger evaluation or `alerts::tick` succeeded for 3 minutes,
- no `deliver::send_due` for 15 minutes (one round can wait for slow
  servers).

Without the database none of these succeed and the address cannot be read,
so there is no heartbeat either. "Slow" parts do not stop it: they open a
problem, and alerts still work. How it goes is kept in memory
(`heartbeat::status`) and shown in `/system/health`;
`POST /system/heartbeat` sends one now, whatever the state.
