# Self-monitoring and System health (developer notes, D10)

Sentinel watches itself the same way it watches everything else: its
numbers are metrics on a host, and triggers on that host open problems.

## The "sentinel" host

`health::system_host` finds the host remembered in the setting
`system.host_id`, or creates it on first run: name `sentinel` (or
`sentinel-server` if taken), top folder, `check_mode = 'none'` (no up/down
check: if Sentinel is down, nothing would report it anyway), plus the
three `DEFAULT_TRIGGERS`. The creation is audited as the system actor.
If someone removes the host, the setting stays and it is **not** brought
back; deleting the setting brings it back at the next start.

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

The rates and the database growth (today's size against the sample about
a day ago, once 20 h of history exist) are kept in memory for the page.

Default triggers (users can edit or remove them like any other):

| Trigger | Expression | Recovery | Severity |
| --- | --- | --- | --- |
| Checks running late | `avg(poll_lag_p95_ms, 5m) > 30000` | `< 10000` | High |
| Result queue filling up | `avg(ingest_queue_pct, 5m) > 80` | `< 50` | High |
| Database short of memory | `avg(db_cache_hit_pct, 1h) < 90` | `> 95` | Warning |

A unit test checks that each default parses and reads only metrics the
sampler records.

## `GET /api/v2/system/health`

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

Tests: `health.rs` unit tests; `tests/health.rs` (host and triggers made
once, samples recorded and readable by triggers, the endpoint, permission,
a removed host stays removed).
