# Trigger expressions (developer notes, D9)

D9 is split in three PRs:

| Part | What | Where |
| --- | --- | --- |
| D9a | The language: parser and evaluator, pure | `sentinel-state/src/expr.rs` |
| D9b | Triggers stored per host (optionally shown under a service), evaluated every 30 s, problems keyed by trigger | `sentinel-store/src/triggers.rs`, `sentinel-server/src/triggers.rs`, `api/triggers.rs` |
| D9c | Expression tester: replay the last 7 days from the metrics store | `sentinel-server/src/triggers.rs` (`replay`), `POST /hosts/{id}/triggers/test` |

## The language (`sentinel_state::expr`)

`parse(&str) -> Result<Expr, ExprError>`: a hand-written recursive descent
parser. Precedence, lowest first: `or`, `and`, `not`, one comparison (no
chains), `+ -`, `* /`, unary minus, atoms (number, function call,
parentheses). Keywords are any case. Limits: 2,000 characters, 50 calls,
nesting 32, windows 1 s to 31 days or `#1` to `#1000`. `ExprError.at` is
the character index of the mistake, for the editor to underline.

Metrics are `MetricRef { host, metric, instance }`: `name`,
`name[instance]` (raw up to `]`, trimmed, or `"quoted"` with `\` escapes),
`/host/name[...]` for another host. Each distinct metric is listed once in
`Expr::metrics()`; calls point at it by index.

`Expr::eval(&dyn Source, now) -> Evaluation`: `Source::samples(metric)`
returns that metric's samples oldest first; samples after `now` are
ignored (binary search), so the tester can hand over a week once and
evaluate at every sample time. Values are `Option<f64>`: `None` is
unknown, from a function without data, division by zero or a non-finite
result. Comparisons are 1/0; `and`/`or` are three-valued (Kleene).
`Evaluation.calls` gives each call's text and value, for "why did this
fire" and the tester.

`Expr::needs()` says how much history each metric needs (seconds and
sample count) so D9b loads only that.

Function details: time windows are `(now - w, now]`; `count` and `nodata`
are never unknown; `percentile` is nearest rank; `trendline` is a least
squares fit (time relative to `now` for precision) evaluated at
`now + ahead`, unknown with fewer than 2 samples. Float equality uses a
relative epsilon.

Tests: `expr.rs` unit tests (functions, logic, time, metric syntax,
explanations, every error message and its position).

## Stored triggers (D9b)

Tables (`0023_triggers.sql`): `triggers` (host, `service` it is shown
under or `''`, `name` unique per host in any case, `expression`,
`recovery` or NULL, `severity`, `enabled`) and `trigger_state` (the last
evaluation: `firing`, `unknown`, `since`, `last_eval`, `output`, `calls`
JSON). Both cascade with the host; removing a service removes the
triggers shown under it; renaming a service moves them
(`services::rename_history`).

Problems use the existing key `(host_id, service, trigger)` with the
trigger's name, so they sit beside the service's own state problem.
**Open problems are the truth**: each evaluation reads `open_for(key)`
rather than `trigger_state.firing`, so a problem closed elsewhere is not
reopened or closed twice.

Evaluation (`triggers::evaluate_one`, every `EVALUATE_EVERY` = 30 s from
`spawn_evaluator`, started with the scheduler, so `SENTINEL_CHECKS=off`
stops it too):

1. `store::due`: enabled triggers on enabled hosts whose service (if any)
   is enabled.
2. `Resolver` finds each `MetricRef`'s series: the trigger's service,
   then the host check (`''`), then the only service that has it; other
   hosts are found by name. Text series are skipped, and so are the host
   check's series on a host whose check mode is `none`: they get no new
   values.
3. `load_samples` reads, per series, the larger of the time window and
   the sample count that `Expr::needs()` asks for (both expressions).
4. `decide(firing, fires, recovers)` (pure, unit tested): not firing →
   open on true; firing → close when the recovery expression is true, or,
   without one, when the expression is false. Unknown never changes
   anything.
5. The problem text is `name: call = value; ...` (1,000 characters max);
   while firing, `problems::update` keeps it current. `trigger_state` is
   saved in the same transaction.

Edits (`Triggers::update`): a rename moves its problems
(`rename_problems`); a change of expression, recovery, service or
enabled closes the open problem ("Trigger changed" / "Trigger turned
off") and clears `trigger_state`. Delete closes with "Trigger removed".
Audit entries leave out `status`.

API: `GET/POST /api/v2/hosts/{id}/triggers`,
`POST /api/v2/hosts/{id}/triggers/check` (parse error position and where
each metric resolves, for the editor), `GET/PUT/DELETE
/api/v2/triggers/{id}`. Changes need `inventory.edit` on the host.

Tests: `tests/triggers.rs` (validation, check, name clash, audit;
open, hysteresis, close, unknown, rename, edit, delete).

`manual_close` lets people close its problem; `trigger_state.dismissed`
then keeps it closed until the expression was false once
([problems.md](problems.md)).

## Expression tester (D9c)

`POST /api/v2/hosts/{id}/triggers/test` with `{service, expression,
recovery?, days (1-7)}` replays over recorded data (read access to the
host is enough; it changes nothing):

1. `load_samples(.., from = now - days, to = now)` reads each series once
   for the whole period plus each metric's window (and `#count`) before
   `from`.
2. `replay_times`: `from`, every sample time at most once a minute, and
   `now`; thinned evenly to `TEST_MAX_STEPS` (10,080).
3. `replay` (pure, unit tested) walks those times with the live
   evaluator's `decide`, starting not firing, and returns the firings
   (`periods`, at most 200, `more` past that) with the values that opened
   and cleared each, `times_fired`, `firing_seconds` and
   `unknown_seconds` (time between evaluations that could not tell).

`Expr::eval` binary-searches each metric's samples up to `now`, so a
week is loaded once. Each step costs the window's samples, so a 31-day
`avg` at every minute is the worst case; the step cap bounds it.
