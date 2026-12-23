-- Sentinel 2, migration 0029: hosts whose host check was taken away before
-- the server cleaned up after it. They kept the check's last result (an old
-- error on a healthy host) and its open problem. From now on the server
-- does this when the host check is set to none. State changes, closed
-- problems and measured values stay. Developer notes: v2/docs/dev/hosts.md.
UPDATE problems p SET closed_at = now(), close_note = 'Host check removed'
FROM hosts h
WHERE h.id = p.host_id AND h.check_mode = 'none'
  AND p.service = '' AND p.trigger = '' AND p.closed_at IS NULL;

DELETE FROM check_status cs USING hosts h
WHERE h.id = cs.host_id AND h.check_mode = 'none' AND cs.service = '';
