-- Services of a host without a check of its own, such as an outside service,
-- were told at once: only a host problem waited for the parents. During an
-- outage it was chance whether the parent or the service was found first.
-- Developer notes: v2/docs/dev/one-outage-one-alert.md.
CREATE OR REPLACE VIEW problems_held AS
    SELECT p.id, p.host_id, p.service, p.trigger, t.since,
           greatest(t.since, CASE WHEN p.trigger = '' THEN
                    to_timestamp((own.status->>'last_hard_change')::bigint) END) AS held_from,
           -- Its cause is over, and it was not checked since.
           (p.root_over_at IS NOT NULL AND p.trigger = ''
            AND coalesce(own.last_check < p.root_over_at, false))
           -- What it depends on: the parents of a host that is down, the host
           -- and the services of anything else. One parent known to be up is
           -- enough. A host without a check of its own says nothing, so its
           -- services wait for its parents instead.
           OR CASE WHEN p.trigger = '' AND EXISTS (SELECT 1 FROM redundancy_problems g
                                                   WHERE g.host_id = p.host_id AND g.service = p.service) THEN
                  false
              WHEN p.service = '' AND p.trigger = '' THEN
                  (EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id)
                   AND NOT EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id
                                     AND s.state = 'UP' AND s.last_check >= t.since))
                  OR EXISTS (SELECT 1 FROM redundancy_awaited(p.host_id, '', t.since))
              ELSE
                  EXISTS (SELECT 1 FROM hosts h JOIN check_status hs ON hs.host_id = h.id AND hs.service = ''
                          WHERE h.id = p.host_id AND h.check_mode <> 'none' AND hs.state <> 'PENDING'
                            AND NOT (hs.state = 'UP' AND hs.last_check >= t.since))
                  OR (ph.check_mode = 'none'
                      AND EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id)
                      AND NOT EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id
                                        AND s.state = 'UP' AND s.last_check >= t.since))
                  OR EXISTS (SELECT 1 FROM service_dependency_states s
                             WHERE s.host_id = p.host_id AND s.service = p.service
                               AND (s.state = 'CRITICAL' OR s.last_check < t.since))
                  OR (p.trigger = '' AND EXISTS (SELECT 1 FROM redundancy_awaited(p.host_id, p.service, t.since)))
              END AS waits
    FROM problems p
    JOIN hosts ph ON ph.id = p.host_id AND ph.alerts
    LEFT JOIN check_status own ON own.host_id = p.host_id AND own.service = p.service
    CROSS JOIN LATERAL (
        SELECT greatest(p.root_over_at,
                        CASE WHEN p.trigger = '' THEN to_timestamp((own.status->>'last_change')::bigint) END,
                        CASE WHEN p.trigger <> '' THEN p.opened_at END) AS since
    ) t
    WHERE p.closed_at IS NULL AND p.held AND p.root_id IS NULL
      AND NOT (p.trigger = '' AND coalesce((own.status->>'flapping')::bool, false));
