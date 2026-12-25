# Latency

Task F5 of phase 4. Help: [latency](../../help/latency.md).

| Part | Where |
| --- | --- |
| The check | `probes::Latency`, `LatencyParams` (`crates/sentinel-server/src/probes.rs`) |
| Kind | `services.kind = 'latency'` (migration 0151) |
| Reading | `sentinel_store::latency`, `GET /api/v2/latency` and `/latency/{id}` (`api/latency.rs`) |
| Circuits to choose from | `GET /api/v2/circuits` |
| Page | `web/src/pages/Latency.tsx`, `LatencyTarget.tsx`, `web/src/latency/` |

## A target is a service

So alerts, problems, downtimes, dependencies, "check now", retention and permissions are
those of every other check, and there is no table of its own. `params.target` is another
address than the host's, `params.circuit` the id of a circuit. That id has no foreign key:
when the circuit goes, the target stays and shows its host instead.

## A run

20 pings, 2.5 seconds apart, from the shared `Pinger`. A run lasts most of a minute, so
`ProbeKind::timing` fixes interval and timeout at 60 seconds whatever the folder says, and
it has a semaphore of its own (`scheduler.concurrency_latency`, 500): it must not hold a
place of the short pings.

Measured: `loss`, `rtt_min`, `rtt_median`, `rtt_max`, `jitter`. The median is judged, not
the average: one slow answer is no slow line. Without any answer only `loss` is written.

## Reading

`Resolution` picks minutes, 5 minutes, hours or days by how long the time is, like
the graphs. Best is the minimum of the minima and worst the maximum of the maxima, so
averaging never hides a spike; typical, jitter and loss are averages.

The API leaves out the name of a circuit whose site the caller may not see.

## Drawing

`shape()` in `latency.ts` makes both paths; a hole of more than 2.5 steps, or a piece
without answers, breaks them. Loss has a lane of its own below, never a second axis. The top
of the axis leaves out the slowest 2 % (`topOf`): one answer of 900 ms must not flatten a
day at 5 ms. The numbers in the tooltip and above the graph are the real ones.
