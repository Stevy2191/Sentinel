-- States and a day of measurements for the demo hosts (e2e/seed.ts), as if
-- checks had run. The annex lost its switch; two services are in trouble.
WITH said (host, service, state, minutes, output) AS (VALUES
    ('annex-dist-01', '', 'DOWN', 42, 'CRITICAL: no replies from 10.20.40.2 (5 sent).'),
    ('annex-dist-01', 'Ping', 'CRITICAL', 42, 'CRITICAL: no replies from 10.20.40.2 (5 sent).'),
    ('annex-dist-01', 'SSH', 'CRITICAL', 42, 'CRITICAL: 10.20.40.2 port 22: no answer within 5 s.'),
    ('annex-acc-01', '', 'UNREACHABLE', 41, 'No replies from 10.20.40.11 (5 sent).'),
    ('annex-acc-01', 'Ping', 'UNKNOWN', 41, 'UNKNOWN: the host cannot be reached.'),
    ('annex-fs-01', '', 'UNREACHABLE', 41, 'No replies from 10.20.41.5 (5 sent).'),
    ('annex-fs-01', 'Ping', 'UNKNOWN', 41, 'UNKNOWN: the host cannot be reached.'),
    ('annex-fs-01', 'File sharing', 'UNKNOWN', 41, 'UNKNOWN: the host cannot be reached.'),
    ('sql-01', 'SQL', 'CRITICAL', 190, 'CRITICAL: 10.20.61.21 port 1433: connection refused.'),
    ('www.example.org', 'Certificate', 'WARNING', 2880, 'WARNING: Expires in 12 days (limit 14).'),
    ('www.example.org', 'Domain', 'OK', 40000, 'OK: example.org expires in 233 days.'),
    ('core-sw-02', 'Ping', 'WARNING', 65, 'WARNING: Round trip 148 ms (limit 100 ms). 5 of 5 replies, jitter 22 ms.')
), checks AS (
    SELECT id AS host_id, name AS host, '' AS service, check_mode AS kind FROM hosts WHERE name <> 'print-hq-01'
    UNION ALL
    SELECT s.host_id, h.name, s.name, s.kind FROM services s JOIN hosts h ON h.id = s.host_id WHERE h.name <> 'print-hq-01'
)
INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
SELECT c.host_id, c.service,
       coalesce(s.state, CASE WHEN c.service = '' THEN 'UP' ELSE 'OK' END), 'hard',
       coalesce(s.output, CASE c.kind
           WHEN 'icmp' THEN 'OK: 5 of 5 replies, round trip 1.2 ms (0.9 to 1.5 ms), jitter 0.4 ms.'
           WHEN 'tcp' THEN 'OK: connected in 1.4 ms.'
           WHEN 'http' THEN 'OK: 200 in 84 ms.'
           WHEN 'dns' THEN 'OK: 1 answer in 3.1 ms.'
           ELSE 'OK: 5 of 5 replies, round trip 1.2 ms.' END),
       now() - c.host_id % 50 * interval '1 second',
       jsonb_build_object('last_change', extract(epoch FROM now())::bigint - 60 * coalesce(s.minutes, 20000 + 700 * c.host_id))
FROM checks c LEFT JOIN said s ON s.host = c.host AND s.service = c.service
ON CONFLICT (host_id, service) DO NOTHING;

INSERT INTO series (host_id, service, metric, kind, unit)
SELECT c.host_id, c.service, m.metric, 'gauge', m.unit
FROM check_status c
LEFT JOIN services s ON s.host_id = c.host_id AND s.name = c.service
JOIN (VALUES
    ('icmp', 'rtt_avg', 'ms'), ('icmp', 'loss', '%'), ('tcp', 'connect_time', 'ms'),
    ('http', 'response_time', 'ms'), ('dns', 'response_time', 'ms')) m (kind, metric, unit)
    ON m.kind = coalesce(s.kind, 'icmp')
ON CONFLICT DO NOTHING;

INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes',
       CASE s.metric WHEN 'loss' THEN 0
            ELSE round(((CASE s.metric WHEN 'response_time' THEN 60 ELSE 1.2 END)
                 * (1.4 + sin(n / 23.0 + s.id) * 0.3 + random() * 0.25))::numeric, 2) END
FROM series s CROSS JOIN generate_series(0, 287) n
-- The annex has said nothing since its switch went down.
WHERE NOT (n < 9 AND s.host_id IN (SELECT id FROM hosts WHERE name LIKE 'annex-%'));
