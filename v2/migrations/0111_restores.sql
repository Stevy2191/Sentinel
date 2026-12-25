-- Sentinel 2, migration 0111: restores (phase 4, H2). Written into the
-- restored database before it takes the place of the other one. Developer
-- notes: v2/docs/dev/backups.md.

CREATE TABLE restores (
    id        BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- When the backup was made.
    backup_at TIMESTAMPTZ NOT NULL,
    contents  TEXT NOT NULL CHECK (contents IN ('full', 'settings')),
    file      TEXT NOT NULL,
    -- Empty: the command.
    asked_by  TEXT NOT NULL DEFAULT ''
);

-- As before, with one more reason: what a restored problem says is as old as
-- the backup, so nobody hears of it before its check ran again, at the latest
-- after 15 minutes.
CREATE OR REPLACE FUNCTION alert_pause(p problems, at_time TIMESTAMPTZ) RETURNS TEXT LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN NOT p.announced THEN 'held'
        WHEN downtime_at(p.host_id, p.service, at_time) IS NOT NULL THEN 'downtime'
        WHEN NOT (SELECT h.alerts FROM hosts h WHERE h.id = p.host_id) THEN 'alerts_off'
        WHEN p.root_id IS NOT NULL THEN 'symptom'
        WHEN p.suppressed_until > at_time THEN 'suppressed'
        WHEN p.trigger = '' AND EXISTS (
            SELECT 1 FROM check_status c WHERE c.host_id = p.host_id AND c.service = p.service
              AND coalesce((c.status ->> 'flapping')::boolean, false)) THEN 'flapping'
        -- Its cause is over: it counts again after a newer check, at the
        -- latest after 5 minutes.
        WHEN p.root_over_at IS NOT NULL AND p.trigger = ''
             AND at_time < p.root_over_at + interval '5 minutes' AND EXISTS (
            SELECT 1 FROM check_status c WHERE c.host_id = p.host_id AND c.service = p.service
              AND c.last_check < p.root_over_at) THEN 'waiting'
        WHEN EXISTS (
            SELECT 1 FROM restores r
            WHERE p.opened_at < r.at AND at_time < r.at + interval '15 minutes' AND NOT EXISTS (
                SELECT 1 FROM check_status c WHERE c.host_id = p.host_id AND c.service = p.service
                  AND c.last_check >= r.at)) THEN 'restored'
        WHEN p.acked_at IS NOT NULL AND p.ack_stops_escalation THEN 'acknowledged'
    END
$$;
