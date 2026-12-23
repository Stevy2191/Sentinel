# Trigger expressions (developer notes, D9)

D9 is split in three PRs:

| Part | What | Where |
| --- | --- | --- |
| D9a | The language: parser and evaluator, pure | `sentinel-state/src/expr.rs` |
| D9b | Triggers stored per host or service, evaluated as results arrive, problems keyed by trigger | server (to come) |
| D9c | Expression tester: replay the last 7 days from the metrics store | server (to come) |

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
