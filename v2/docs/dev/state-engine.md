# State engine (developer notes)

Crate: `crates/sentinel-state` (pure: no clock, database or network).
Tests: unit tests in each module, issue tests in `tests/issues.rs`.

## Pieces

| Module | What |
| --- | --- |
| `state` | `ServiceState` (OK, WARNING, CRITICAL, UNKNOWN, PENDING), `HostState` (UP, DOWN, UNREACHABLE, PENDING), `StateType` (soft, hard), `Severity` (Information to Disaster), `SeverityMap` (default WARNING → Warning, CRITICAL and DOWN → High, UNKNOWN → Average; settable per rule) |
| `threshold` | `Thresholds`: upper and lower `Levels` (WARN, CRIT, and recovery levels), `Measure` (absolute, percent of the sample's total, rate per second), `for_seconds`, unit and label for the output |
| `machine` | `step`, `stale`, `reset`; `Status` (stored), `Input`, `Event`, `Config` |

## How a result is judged

1. A check (or the ingest pipeline with `Thresholds::evaluate`) turns a
   value into a state and an output such as `94 % used, CRIT at 90 %`.
   Levels include the level itself (exactly 90 is CRIT). Recovery levels
   hold a state until the value is back past them (open above 90, close
   below 85). `for_seconds` keeps the state OK until a level has been
   breached that long. A rate's first sample, or a counter that went
   back, is PENDING: it changes nothing but the output.
2. `step(config, status, input)` returns the new `Status`, the `Event`s
   and the seconds until the next check.
   - A bad result after a good state is SOFT, attempt 1; each further bad
     result adds one; at `max_attempts` it turns HARD. Soft bad states are
     retried every `retry_interval`. `max_attempts = 1` is hard at once.
   - Only HARD states open, update and close problems. One problem per
     status: `ProblemOpened` when the hard state goes bad, `ProblemUpdated`
     when it changes between bad states or the severity changes,
     `ProblemClosed` when it is good again.
   - UNREACHABLE opens nothing and leaves an open DOWN problem as it is.
   - Results older than the last one are `Ignored`.
3. **Flapping:** the last `window` (21) states; the share of consecutive
   pairs that differ. Above `start_percent` (30) flapping starts, below
   `stop_percent` (20) it stops. Only judged once the window is full.
4. **Quiet:** while `input.suppressed` (downtime) or flapping, events
   still happen but with `notify: false`, and the problem is marked
   `held`. The first result after that, with the problem still open, emits
   one `Notify`. A recovery is only announced if the opening was (#23).
5. **Stale:** `stale(config, status, now, state)` gives an input (UNKNOWN
   for services, DOWN for a heartbeat host check) once nothing has come
   for `stale_after_intervals` (3) check intervals: "No data for 12 min
   (expected every 1 min)." It carries `based_on` = the status's last
   check; `step` drops it if a result arrived since (#31). The sweep
   (`Judge::sweep_stale`) feeds it with `max_attempts = 1`: the 3 quiet
   intervals are the confirmation, so the state is HARD and the problem
   opens at once. It uses the kind's interval floor
   (`ProbeKind::min_timing`, domain expiry 12 h), as the scheduler does.
   Push checks use their own period plus grace instead (`docs/dev/push.md`).
6. **Reset** (pause, disable, check changed): back to PENDING, the open
   problem closed with `notify: false` (#30).

## How D3 uses it

Done in `crate::ingest` (see `ingest.md`). Pausing does not call `reset`:
`Hosts::set_state` closes the problems and deletes the stored status
directly, which has the same effect (PENDING next time, nobody told).

The original brief:

- Keep `Status` in its own table, one row per service or host check,
  written only by the engine (#33). Before each step, set
  `status.problem` from the problems table (open problems are the truth,
  #23); the engine then opens or closes to match the hard state.
- Turn events into problem rows: `ProblemOpened` inserts (the partial
  unique index guarantees one open problem per key, #24),
  `ProblemUpdated` updates severity and output, `ProblemClosed` closes,
  `Notify` and `notify: true` go to alerting (phase 2).
- Run `stale` for every service on a timer, and feed its verdict to `step`
  in the same transaction that reads the status (`FOR UPDATE`).
- On pause, call `reset` in `Hosts::set_state`'s transaction.

## Not in D1

Trigger expressions and the tester (D9), host parents and path outages
(phases 2 and 6; the caller decides UNREACHABLE for now), predictive and
forecast thresholds (phase 3 and later).
