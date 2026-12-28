-- Sentinel 2, migration 0201: values that come late (phase 5, B2).
--
-- An agent that could not reach the server keeps up to 24 hours and sends
-- them afterward. The averages were only made again for the last hour (5
-- minutes) and day (1 hour), so an outage would have stayed a hole in every
-- longer graph. TimescaleDB makes only those again where something changed,
-- so looking further back costs little on an ordinary day.
--
-- The oldest first: a run is done in steps of 10 averages, and after a step a
-- graph takes everything older than its newest one from the averages. With the
-- newest first, which is the default, the others were missing until the end.
SELECT remove_continuous_aggregate_policy('metrics_5m');
SELECT add_continuous_aggregate_policy('metrics_5m',
    start_offset => INTERVAL '26 hours', end_offset => INTERVAL '5 minutes',
    schedule_interval => INTERVAL '5 minutes', refresh_newest_first => false);
SELECT remove_continuous_aggregate_policy('metrics_1h');
SELECT add_continuous_aggregate_policy('metrics_1h',
    start_offset => INTERVAL '30 hours', end_offset => INTERVAL '1 hour',
    schedule_interval => INTERVAL '30 minutes', refresh_newest_first => false);
