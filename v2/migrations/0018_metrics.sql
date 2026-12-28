-- Sentinel 2, migration 0018: metrics store (task D2).
--
-- `series` names what is measured (host, service, metric, instance);
-- `metrics` is one narrow hypertable of points keyed by `series_id`:
-- 1-day chunks, compressed after 2 days, raw points kept 30 days.
-- Continuous aggregates at 5 minutes, 1 hour and 1 day (created WITH NO
-- DATA because a migration runs in one transaction; their refresh
-- policies fill them). Raw points and the 5-minute and hourly aggregates
-- have retention policies (#26, #36, #43); the server re-applies the
-- `retention.*` settings at start and every hour. Daily aggregates are
-- kept (small). Developer notes: v2/docs/dev/metrics.md.

CREATE TABLE series (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- The service it belongs to; '' for the host check.
    service     TEXT NOT NULL CHECK (length(service) <= 200),
    metric      TEXT NOT NULL CHECK (metric ~ '^[a-z0-9][a-z0-9_.]{0,99}$'),
    -- Which one, when a service measures several (an interface, a disk).
    instance    TEXT NOT NULL DEFAULT '' CHECK (length(instance) <= 200),
    kind        TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN ('gauge', 'counter', 'text')),
    unit        TEXT NOT NULL DEFAULT '' CHECK (length(unit) <= 20),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (host_id, service, metric, instance)
);

-- No foreign key to `series`: points of a deleted series age out with
-- retention instead of a cascade through compressed chunks.
CREATE TABLE metrics (
    series_id   BIGINT NOT NULL,
    at          TIMESTAMPTZ NOT NULL,
    value       DOUBLE PRECISION,
    text        TEXT CHECK (length(text) <= 2000),
    CHECK ((value IS NULL) <> (text IS NULL))
);
SELECT create_hypertable('metrics', by_range('at', INTERVAL '1 day'));
CREATE INDEX metrics_series_at ON metrics (series_id, at DESC);
ALTER TABLE metrics SET (
    timescaledb.compress,
    timescaledb.compress_segmentby = 'series_id',
    timescaledb.compress_orderby = 'at DESC'
);
SELECT add_compression_policy('metrics', INTERVAL '2 days');
SELECT add_retention_policy('metrics', INTERVAL '30 days');

CREATE MATERIALIZED VIEW metrics_5m
WITH (timescaledb.continuous, timescaledb.materialized_only = false) AS
SELECT series_id, time_bucket(INTERVAL '5 minutes', at) AS bucket,
       avg(value) AS avg, min(value) AS min, max(value) AS max, count(value) AS samples
FROM metrics WHERE value IS NOT NULL
GROUP BY series_id, bucket
WITH NO DATA;

CREATE MATERIALIZED VIEW metrics_1h
WITH (timescaledb.continuous, timescaledb.materialized_only = false) AS
SELECT series_id, time_bucket(INTERVAL '1 hour', bucket) AS bucket,
       sum(avg * samples) / nullif(sum(samples), 0) AS avg,
       min(min) AS min, max(max) AS max, sum(samples)::BIGINT AS samples
FROM metrics_5m
GROUP BY series_id, time_bucket(INTERVAL '1 hour', bucket)
WITH NO DATA;

CREATE MATERIALIZED VIEW metrics_1d
WITH (timescaledb.continuous, timescaledb.materialized_only = false) AS
SELECT series_id, time_bucket(INTERVAL '1 day', bucket) AS bucket,
       sum(avg * samples) / nullif(sum(samples), 0) AS avg,
       min(min) AS min, max(max) AS max, sum(samples)::BIGINT AS samples
FROM metrics_1h
GROUP BY series_id, time_bucket(INTERVAL '1 day', bucket)
WITH NO DATA;

SELECT add_continuous_aggregate_policy('metrics_5m',
    start_offset => INTERVAL '1 hour', end_offset => INTERVAL '5 minutes',
    schedule_interval => INTERVAL '5 minutes');
SELECT add_continuous_aggregate_policy('metrics_1h',
    start_offset => INTERVAL '1 day', end_offset => INTERVAL '1 hour',
    schedule_interval => INTERVAL '30 minutes');
SELECT add_continuous_aggregate_policy('metrics_1d',
    start_offset => INTERVAL '7 days', end_offset => INTERVAL '1 day',
    schedule_interval => INTERVAL '6 hours');

ALTER MATERIALIZED VIEW metrics_5m SET (timescaledb.compress = true);
ALTER MATERIALIZED VIEW metrics_1h SET (timescaledb.compress = true);
ALTER MATERIALIZED VIEW metrics_1d SET (timescaledb.compress = true);
SELECT add_compression_policy('metrics_5m', compress_after => INTERVAL '7 days');
SELECT add_compression_policy('metrics_1h', compress_after => INTERVAL '30 days');
SELECT add_compression_policy('metrics_1d', compress_after => INTERVAL '90 days');

SELECT add_retention_policy('metrics_5m', INTERVAL '365 days');
SELECT add_retention_policy('metrics_1h', INTERVAL '1825 days');
-- Daily aggregates are kept forever (small; see the plan's retention table).
