-- Sentinel 2, migration 0064: a warning when the machine Sentinel runs on is
-- busy for long (owner request).
--
-- New servers get it from `health::DEFAULT_TRIGGERS`; this gives it to those
-- that already have a host for Sentinel itself. A trigger somebody already
-- gave this name stays as it is. Developer notes:
-- v2/docs/dev/self-monitoring.md.
INSERT INTO triggers (host_id, service, name, expression, recovery, severity)
SELECT h.id, '', 'Server CPU busy', 'avg(cpu_pct, 10m) > 90', 'avg(cpu_pct, 10m) < 80', 'warning'
FROM hosts h
WHERE to_jsonb(h.id) = (SELECT value FROM settings WHERE key = 'system.host_id')
ON CONFLICT (host_id, lower(name)) DO NOTHING;
