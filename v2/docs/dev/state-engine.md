# State engine (developer notes)

Turns check results into states, and states into problems. Crate:
`crates/sentinel-state`. It is pure: no clock, database or network. Callers
pass the time, the stored status and the new result, and get back the new
status and what happened.

Tests: unit tests in each module, and one named test per issue in
`tests/issues.rs`. How the server calls it is in [ingest.md](ingest.md).

## Pieces

| Module | What |
| --- | --- |
| `state` | `ServiceState`, `HostState`, `StateType` (soft, hard), `Severity`, `SeverityMap`; `Kind`, the trait that lets one machine serve hosts and services |
| `machine` | `step`, `stale`, `reset`; `Status` (what is stored), `Input` (a result), `Event` (what happened), `Config` |
| `threshold` | `Thresholds`: a number to a state and an output line |

## States

| Service | Host | Meaning | Opens a problem, by default |
| --- | --- | --- | --- |
| OK | UP | Good | No |
| WARNING | | Works, look soon | Yes, severity Warning |
| CRITICAL | DOWN | Does not work | Yes, High |
| UNKNOWN | | Sentinel cannot tell | Yes, Average |
| | UNREACHABLE | No answer, but its parents are down too | No; a DOWN problem already open stays as it is |
| PENDING | PENDING | Not checked yet | No |

`SeverityMap` changes the severities. A host check never warns: the
scheduler counts a probe's WARNING as UP, and CRITICAL or UNKNOWN as DOWN.

## The rules

### 1. A bad result must repeat before it counts

A state is **soft** until it is confirmed, then **hard**. Only hard states
open, change and close problems.

- The first bad result after a good one is soft, attempt 1.
- Each further bad result adds an attempt, even if the kind of bad changes
  (WARNING, then CRITICAL). At `max_attempts` (3) the state turns hard.
- While soft, the check runs every `retry_interval` instead of every
  `check_interval`.
- A good result is hard at once, and the count starts over.
- Once hard, a change between bad states is hard at once too.
- `max_attempts = 1` means hard at the first bad result.

With the defaults (3 attempts, 60 s for both intervals):

| Time | Result | State | Attempt | What happens |
| --- | --- | --- | --- | --- |
| 0:00 | OK | OK, hard | 1 | |
| 1:00 | CRITICAL | CRITICAL, soft | 1 | Nothing: might be a blip |
| 2:00 | CRITICAL | CRITICAL, soft | 2 | Nothing |
| 3:00 | CRITICAL | CRITICAL, hard | 3 | **Problem opens**, severity High |
| 4:00 | WARNING | WARNING, hard | 3 | Same problem, severity now Warning |
| 5:00 | OK | OK, hard | 1 | **Problem closes** |

Had 3:00 been OK, no problem would ever have opened.

### 2. One problem per check

| Event | When |
| --- | --- |
| `ProblemOpened` | The hard state is bad and no problem is open |
| `ProblemUpdated` | The hard state changed between bad states, or its severity changed |
| `ProblemClosed` | The hard state is good again |

A repeat of the same bad result gives no problem event. The open problem is
an *input*: the caller sets `Status::problem` from the problems table before
each step, because the table is the truth (#23). A problem that was closed
by other means is therefore not remembered, and one that is missing is
opened by the next bad hard result.

### 3. Flapping holds notifications

A check that keeps changing its mind should not send a message each time.
The engine looks at the last 21 states, which is 20 steps from one to the
next:

- more than 30 % of steps changed (7 or more of 20): flapping **starts**;
- fewer than 20 % (3 or fewer): it **stops**;
- in between nothing changes, so flapping does not itself flap.

It is only judged once 21 results are in. Soft states count.

### 4. Quiet means recorded, not announced

While a check is flapping, or a result is `suppressed` (downtime), states
and problems change as usual. Only the `notify` flag on the events is off
(#23):

- A problem opened or updated while quiet is marked `held`.
- The first result after the quiet ends, with the problem still open, gives
  one `Notify` with the latest output.
- A recovery is announced only if the opening was, and never while quiet.
  Nobody hears "recovered" about something they were not told of.

The server passes every result as `suppressed`: `telling::settle` knows more
(downtime, causes, parents) and is the one that lets problems go. See
[one-outage-one-alert.md](one-outage-one-alert.md).

### 5. Silence is a result too

`stale` returns an `Input` when nothing has come for
`stale_after_intervals` (3) check intervals: UNKNOWN for a service, DOWN for
a host that reports by heartbeat. The output says "No data for 12 min
(expected every 1 min)."

- The verdict goes through `step` like any result, but the stale sweep
  (`Judge::sweep_stale`) feeds it with `max_attempts = 1`: the 3 quiet
  intervals already are the confirmation, so the state is **hard** and
  the problem opens after 3 intervals (the plan's rule), not 9.
- The interval is the kind's, with its floor (`ProbeKind::min_timing`:
  domain expiry runs every 12 h, so it is stale after 36 h), as the
  scheduler runs it.
- Push checks are not judged by intervals: they turn CRITICAL once a ping
  is later than their period plus grace ([push.md](push.md)).
- It carries `based_on`, the time of the last result it knew of. If a real
  result lands first, `step` ignores the verdict (#31).
- A check that has never run is PENDING, not stale.

### 6. Results that are not used

| Result | What happens |
| --- | --- |
| Older than the last one | `Ignored`; the status stays as it was |
| A stale verdict overtaken by a real result | `Ignored` |
| PENDING, such as a rate's first sample | Only the output and the time change |

### 7. Reset

`reset` puts a check back to PENDING and closes its problem without telling
anyone, for a check that is paused or disabled (#30). The server gets the
same effect by closing the problems and deleting the `check_status` row,
in the transaction that changes the state.

## Thresholds

`Thresholds::evaluate(sample, memory)` gives a state and an output such as
`94 % used, CRIT at 90 %`.

| Part | Rule |
| --- | --- |
| `measure` | `Absolute`: the value. `Percent`: of the sample's `total`. `Rate`: change per second since the last sample |
| `upper`, `lower` | WARN and CRIT levels on each side. **The level itself counts**: exactly 90 is CRIT. CRIT is tried first |
| `recover_warn`, `recover_crit` | Once bad, stay bad until the value is back past this. Open at 90, close at 85 |
| `for_seconds` | OK until a level has been breached this long |

- A rate's first sample, and a counter that went back (a reboot), are
  PENDING, not a huge or negative rate.
- A percentage with no total, or a value that is not a number, is UNKNOWN.
- `for_seconds` and `max_attempts` add up. The time in `for_seconds` passes
  first, as OK; then the attempts are counted.
- `Memory` (the last raw sample, the held level, since when it is
  breached) must be stored between samples. `Status::thresholds` has room
  for it.

## Calling it

```rust
let outcome = step(&config, &status, Input::new(Timestamp(at), ServiceState::Critical, "timed out"));
// Store outcome.status, act on outcome.events, in one transaction.
```

What a caller must do; `crate::ingest::Judge` is the reference:

1. Read the status and the open problem **with the host row locked**, so
   two results for one check cannot both start from the same status.
2. Set `status.problem` from the problems table.
3. Save the status and act on the events in the same transaction.
4. Never write the status anywhere but `check_status` (#33).

## Settings that reach it

| `Config` field | From | Default |
| --- | --- | --- |
| `max_attempts` | `check.max_attempts` | 3 |
| `check_interval` | `check.interval_seconds` | 60 |
| `retry_interval` | `check.retry_interval_seconds` | 60 |
| `stale_after_intervals`, `flap`, `severity` | Always the default for now | 3; 21, 30 %, 20 %; the table above |

The first three are inherited settings (host > rule > folder > global
default).

## Changing it

- Add a test first. For a rule that comes from an issue, name it
  `issue_NN_...` in `tests/issues.rs`.
- `Status` is stored as JSON. Give a new field `#[serde(default)]`: a
  stored status that no longer parses is replaced by a new one, so every
  check would start over at PENDING.
- Keep it pure. If a rule needs to know something new, add it to `Input` or
  `Config` and let the caller fetch it.

## Not here yet

- Nothing in the server uses `Thresholds`: today's probes compare with their
  own limits.
- Events with `notify: true` are not sent anywhere until alerting (phase
  2).
- Trigger expressions and the tester (D9); forecasts (phase 3 and later).
