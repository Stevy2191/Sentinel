# Check scheduler (developer notes)

Code: `crates/sentinel-server/src/scheduler.rs`. Services table:
`migrations/0020_services.sql`, `sentinel_store::services`. Tests: unit
tests in the module (timing rules, no database) and
`crates/sentinel-server/tests/scheduler.rs` (fake probes, real database).
User-facing: `help/check-scheduling.md`.

## Pieces

| Piece | What |
| --- | --- |
| `services` table | One row per service: `host_id`, `name` (unique per host, any case), `kind` (`icmp`, `tcp`, `http`, `tls`, `dns`, `domain`, `push`), `params` JSONB (probe settings), `state` like hosts. The host's own check is `hosts.check_mode`, not a row. Results, state and problems are keyed by the service *name*; renaming a service will need to move them (service API task) |
| `services::schedule` | Enabled hosts' own checks and enabled services on enabled hosts, with the target (address or DNS name per `check_target`) |
| `specs` | Turns rows into `CheckSpec`s with `check.interval_seconds`, `check.retry_interval_seconds`, `check.max_attempts` resolved by `rules::Evaluator` (host > rule > folder > default). `agent`/`none` host checks and `push` services are skipped |
| `Plan` | Pure timing (ms since start): a min-heap of due times with lazy deletion. Unit-tested |
| `Scheduler` | The task: reloads every 5 s (`reload_every`), wakes at the next due time, spawns each run, and gets `Done` back |
| `Probe` / `Probes` | `fn run(&self, &CheckSpec, timeout) -> ProbeFuture`. D5 to D7 register ICMP, TCP, HTTP, TLS, DNS and domain probes in `main.rs`. A kind with no probe is skipped and counted (`no_probe`) |

## Timing rules (#25)

- **Spread:** a new check's first run is `now + jitter(id) % interval`
  (splitmix64 of the id), so equal intervals spread evenly and keep their
  phase after a restart.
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

Semaphores per pool: ICMP, TCP, HTTP (+TLS), DNS (+domain), sized by the
`scheduler.concurrency_*` settings, re-read at each reload (lowering takes
effect as permits come back). A run gets `min(interval, 60 s)`; the
scheduler's timeout makes it CRITICAL (DOWN for host checks). Probes get
the same timeout and should stop a little earlier with a better message.

## Counters (`Scheduler::stats`, for D10)

`checks`, `running`, `started`, `timed_out`, `overlaps`, `missed`,
`no_probe`, `reload_errors`, and poll lag p50, p95 and max (ms) over the
last 4,096 runs. Lag is measured when the run gets its slot, so waiting
for a concurrency slot counts.

## Load

Each reload reads every enabled host and service plus the rules
evaluator. At the phase 1 target (300 hosts, 20,000 services) that is one
indexed scan every 5 s; G1's load test measures it. If it is too heavy,
reload on change notifications instead (a `LISTEN` channel bumped by
writes to hosts, services, rules and settings).
