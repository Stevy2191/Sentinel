# Metrics store (developer notes)

Schema: `migrations/0018_metrics.sql`. Store: `sentinel_store::metrics`.
Retention settings: `sentinel_server::retention`. Tests:
`crates/sentinel-store/tests/metrics.rs` (including the "every growing
table has retention" check) and `crates/sentinel-server/tests/retention.rs`.

## Tables

| Table | What |
| --- | --- |
| `series` | What is measured: `(host_id, service, metric, instance)`, unique; `kind` gauge, counter or text; `unit`. Deleted with its host. `service` is a name for now (`""` = the host check); when services get a table (D4/E7), keep the name or add `service_id` in a new migration |
| `metrics` | Hypertable of points: `series_id`, `at`, `value` or `text` (exactly one). 1-day chunks, compressed after 2 days (segment by `series_id`), raw kept 30 days. No foreign key to `series`: points of a deleted series age out |
| `metrics_5m`, `metrics_1h`, `metrics_1d` | Continuous aggregates (`avg`, `min`, `max`, `samples`) of number points; 1 h and 1 d are built from the level below (the average is weighted by `samples`). Real-time (`materialized_only = false`), so recent buckets are right before a refresh. Compressed after 2 (chunks of 2 days, 0122), 30 and 90 days; kept 1 year, 5 years, forever |

Created `WITH NO DATA` because a migration runs in one transaction; the
refresh policies (every 5 min, 30 min, 6 h) fill them. They look back 26 hours,
30 hours and 7 days (0201), because agents send late what they kept, and make
only those again where something changed. The oldest first
(`refresh_newest_first => false`), or a graph has a hole while a long run works.
`refresh_continuous_aggregate` cannot run inside a transaction (tests
call it on a plain connection).

## Reading and writing

- `metrics::series` gets or creates a series id (D3 caches it).
- `metrics::insert` writes a batch with one `UNNEST` insert; the ingest
  pipeline (`ingest.md`) writes with `COPY` instead.
- `metrics::read(series, from, to, resolution)` gives buckets, oldest
  first; `Resolution::for_span` picks raw up to 6 h, 5-minute up to 7 days,
  hourly up to 90 days, daily beyond. Text points are left out.
- Times cross the API as seconds since the epoch (`i64`); sqlx has no
  time crate feature yet.

## Retention (#26, #36, #43)

The `retention.metrics_raw_days` (30), `retention.metrics_5m_days`
(365) and `retention.metrics_1h_days` (1825) settings are applied by
`retention::apply` at start and every hour (main.rs's hourly loop), so a
change takes effect within the hour. `metrics::set_retention` replaces a
policy only when the number of days changed.

`every_growing_table_has_retention` fails when a hypertable or continuous
aggregate has no retention policy (unless in `KEPT_HYPERTABLES`) or when
a regular table is not in `NO_RETENTION` with a reason. Every task that
adds a table updates that list, or adds a retention policy or a purge.
