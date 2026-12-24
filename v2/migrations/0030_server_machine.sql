-- Sentinel 2, migration 0030: the machine Sentinel runs on (phase 2, A5).
--
-- The host that is Sentinel itself now also records processor, memory and
-- disk use; servers that already have it get the triggers on them that new
-- ones start with (`health::DEFAULT_TRIGGERS`). A trigger somebody already
-- gave one of these names stays as it is. Developer notes:
-- v2/docs/dev/self-monitoring.md.
INSERT INTO triggers (host_id, service, name, expression, recovery, severity)
SELECT h.id, '', t.name, t.expression, t.recovery, t.severity
FROM hosts h
CROSS JOIN (VALUES
    ('Server disk filling up', 'avg(disk_used_pct, 5m) > 80', 'avg(disk_used_pct, 5m) < 78', 'warning'),
    ('Server disk almost full', 'avg(disk_used_pct, 5m) > 90', 'avg(disk_used_pct, 5m) < 88', 'high'),
    ('Server disk full within a week',
     'count(disk_used_pct, 3d) > 2800 and trendline(disk_used_pct, 3d, 7d) > 100',
     'trendline(disk_used_pct, 3d, 7d) < 95', 'high'),
    ('Server memory almost full', 'avg(memory_pct, 10m) > 90', 'avg(memory_pct, 10m) < 85', 'warning')
) AS t (name, expression, recovery, severity)
WHERE to_jsonb(h.id) = (SELECT value FROM settings WHERE key = 'system.host_id')
ON CONFLICT (host_id, lower(name)) DO NOTHING;
