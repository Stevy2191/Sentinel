# Check scheduler (developer notes)

Code: `crates/sentinel-server/src/scheduler.rs`. Services table:
`migrations/0020_services.sql`, `sentinel_store::services`. Tests: unit
tests in the module (timing rules, no database) and
`crates/sentinel-server/tests/scheduler.rs` (fake probes, real database).
User-facing: `help/check-scheduling.md`.

## Pieces

| Piece | What |
| --- | --- |
| `services` table | One row per service: `host_id`, `name` (unique per host, any case), `kind` (`icmp`, `latency` ([latency.md](latency.md)), `tcp`, `http`, `tls`, `dns`, `domain`, `push`, `snmp`, `date`: a reminder from a [custom field](custom-fields.md), `self`: a part of Sentinel, see [self-monitoring.md](self-monitoring.md)), `params` JSONB (probe settings), `state` like hosts. The host's own check is `hosts.check_mode`, not a row. Results, state and problems are keyed by the service *name*; the service API moves them on rename (`services.md`) |
| `services::schedule` | Enabled hosts' own checks and enabled services on enabled hosts, with the target (address or DNS name per `check_target`) |
| `specs` | Turns rows into `CheckSpec`s with `check.interval_seconds`, `check.retry_interval_seconds`, `check.max_attempts` resolved by `rules::Evaluator` (host > rule > folder > default). `agent`/`none` host checks and `push` services are skipped |
| `Plan` | Pure timing (ms since start): a min-heap of due times with lazy deletion. Unit-tested |
| `Scheduler` | The task: reloads every 5 s (`reload_every`), wakes at the next due time, spawns each run, and gets `Done` back |
| `Probe` / `Probes` | `fn run(&self, &CheckSpec, timeout) -> ProbeFuture`. D5 to D7 register ICMP, TCP, HTTP, TLS, DNS and domain probes in `main.rs`. A kind with no probe is skipped and counted (`no_probe`) |
| `Collector` | Reads a device once for all its `snmp` checks (`CheckId::Device`), and hands over many results together ([devices.md](devices.md)) |

## Timing rules (#25)

- **First run:** a check with no stored result runs at
  `now + jitter(id) % min(interval, 60 s)` (`FIRST_RUN_WITHIN`; splitmix64
  of the id): soon, but spread, so a bulk add is no burst.
- **Settling:** the run after such a first run comes `jitter(id)` into the
  rest of the interval instead of a full interval later, so checks added
  together do not stay bunched in one minute. Never sooner than 60 s or the
  kind's `min_timing` (12 hours for domain expiry).
- **Restart:** a check that has a result (`check_status.last_check`)
  continues from it: due at `last + interval`, or `last + retry_interval`
  while a failure is still soft. Overdue ones run like first runs, within
  60 s. So a restart never starts a long wait over and never asks a
  registry early. Last results are only read for checks new to the plan
  (`Plan::new_hosts`, `services::last_results`).
- **Grid:** when a check starts, its next run is planned at
  `due + k × interval`, the first slot after now. Finishing late does not
  move it (no drift); missed slots are skipped and counted (`missed`).
- **No overlap:** due while still running = skipped (`overlaps`).
- **Retries:** after a failed run (not OK; for host checks not UP or
  WARNING), the next run moves up to `finish + retry_interval` until
  `max_attempts` failures in a row. This mirrors the engine's soft states
  without asking it.
- **Config change:** a new interval applies from the last start
  (`min(due, last_start + interval)`, never in the past).
- **Check now:** `due = now` for each of the host's planned checks that is
  not running. API: `POST /api/v2/hosts/{id}/check-now` (`problems.act` on
  the host; 503 when `AppState.checks` is `None`).

## Limits and timeouts

Semaphores per pool: ICMP, TCP, HTTP (+TLS), DNS (+domain), SNMP (devices), latency, sized by the
`scheduler.concurrency_*` settings, re-read at each reload (lowering takes
effect as permits come back). A run gets `min(interval, 60 s)`
(`ProbeKind::timing` fixes both for latency checks); the
scheduler's timeout makes it CRITICAL (DOWN for host checks). Probes get
the same timeout and should stop a little earlier with a better message.

## Counters (`Scheduler::stats`, for D10)

`checks`, `running`, `started`, `timed_out`, `overlaps`, `missed`,
`no_probe`, `reload_errors`, `reloads`, `last_reload_ms`, and poll lag p50, p95, p99 and max (ms) over the
last 4,096 runs. Lag is measured when the run gets its slot, so waiting
for a concurrency slot counts.

## Load

Each reload reads every enabled host and service plus the rules
evaluator. G1 measured it at about 60 ms for 13,000 checks and 100 ms for
20,000 (release build), every 5 s.

Every change through the API asks for a reload and waits for it
(`Scheduler::reload`). The runner answers **all** reload requests waiting
in its channel with one reload, so a script adding thousands of services
16 at a time costs one reload per batch, not one per service. Before this
(found by G1), adding 20,000 services stalled after about 12,000: each
reload got slower as the plan grew and they ran back to back, keeping
the runner (and so every check) busy. `tests/scheduler.rs`
`many_changes_at_once_share_reloads` guards it. See
[load-test.md](load-test.md).
