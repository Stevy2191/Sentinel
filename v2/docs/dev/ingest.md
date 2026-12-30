# Ingest pipeline and problems (developer notes)

Code: `crates/sentinel-server/src/ingest.rs`. Store:
`sentinel_store::problems`. Schema: `migrations/0019_problems.sql`.
Tests: `crates/sentinel-server/tests/ingest.rs`.

## Flow

```
scheduler (D4) / agents (D8)
      │  CheckResult { host_id, service, at, verdict, output, values }
      ▼
Ingest::submit ──► bounded channel (10,000) ──► one worker
                                                  ├─ Judge::results (one transaction per result, or per host for submit_all)
                                                  │    lock host, skip if not enabled (#30) or a host check it no longer has
                                                  │    load check_status + open problem
                                                  │    sentinel_state::step
                                                  │    events -> problems rows, save check_status
                                                  └─ buffer values -> COPY into metrics
                                                       (every 5,000 values or 1 s)
```

- **Back-pressure.** `submit` never waits: a full channel returns `Full`
  and counts `refused`. `submit_wait` waits for room. `room` takes a place
  first and fills it later: agents are told "taken" only when there is one
  ([agent.md](agent.md)).
- **Many at once.** `submit_all` hands over what one poll of a device found.
  The results of a host are judged in one transaction, in their order, and
  `telling::settle` decides once at the end who is told.
- **One worker.** Results are judged in order, so two results for the same
  check never race. The host row is locked (`FOR UPDATE`) while judging,
  which also serializes with `Hosts::set_state`.
- **Engine settings** come from the inherited `check.max_attempts`,
  `check.interval_seconds` and `check.retry_interval_seconds` (host,
  rules, folders) through `rules::Evaluator`, reloaded at most every 5 s.
- **Latest values** of every series are kept in memory (`Ingest::latest`)
  for pages that show "now" without a query.
- **Counters** (`Ingest::stats`): queued, capacity, accepted, refused,
  judged, values written, batches, last batch size and time, errors. System
  health (D10) shows them.
- `Ingest::flush` waits until everything submitted is judged and written
  (tests, shutdown).

## Tables

| Table | What |
| --- | --- |
| `check_status` | The engine's state per check: `(host_id, service)` key, `""` = host check. `state`, `state_type`, `output`, `last_check` for queries; `status` holds the whole serialized `Status`. Written only by the engine, never by config saves (#33). Deleted with the host, on pause or disable, and (the host check's row) when the check mode becomes `none` |
| `problems` | One row per problem, kept forever. `(host_id, service, trigger)`; `trigger = ''` is the check's own state (triggers arrive in phase 2). A partial unique index allows one open problem per key (#24); opening again bumps `times_fired`. `announced` = people were told, `held` = latest change not told yet. `closed_at` + `close_note` when closed |

Open problems are the truth (#23): before each step the engine's
`status.problem` is set from the problems table, so a problem closed by
hand (phase 2) or by a pause is not resurrected from stale JSON.

## Stale sweep

`spawn_stale_sweep` runs `Judge::sweep_stale` every minute, first two
minutes after the start: right after a restart every check looks quiet, and
the scheduler spreads the overdue ones over the first minute. A check with
no result for 3 intervals (the kind's floor applied, `ProbeKind::min_timing`)
gets a stale verdict through `step`, HARD at once (`max_attempts = 1`):
UNKNOWN for services. "Agent reports" and the host check of `agent` hosts have
their own time and get CRITICAL and DOWN ([agent.md](agent.md)). Push checks get CRITICAL once their ping is later than period
plus grace ([push.md](push.md)). Only enabled services that still exist
are watched. The database is asked only for checks that have been quiet for 3
times the shortest interval in use (`services::quiet`), so the sweep does not
read and lock every check each minute. Other host checks are run by the scheduler, whose lag is
watched instead. Push pings arrive as `CheckResult { passive: true, .. }`,
which `Judge` also treats as HARD at once.

The sweep pauses while the results queue is at least half full: then Sentinel is
late, not the checks. Otherwise it opens a "no data" problem for each of
thousands of checks, and those keep it from catching up (P4-J4). System health
warns about the queue and the late checks instead.

## Not here yet

Notifications for `Notify`/`notify: true` events (phase 2), triggers on
metrics (D9 / phase 2). The scheduler (D4,
`scheduler.md`) submits with `submit_wait`.
