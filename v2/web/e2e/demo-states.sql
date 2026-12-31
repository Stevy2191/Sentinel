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

INSERT INTO device_values (host_id, metric, instance, kind, text, at)
SELECT i.host_id, 'port.poe', i.id::text, 'text', CASE WHEN i.if_index BETWEEN 3 AND 9 THEN 'on' WHEN i.if_index = 20 THEN 'fault' ELSE 'waiting' END, now() - interval '3 minutes'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
WHERE h.name = 'core-sw-02' AND i.if_index <= 24;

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

-- When it all happened: the states above, and two bad mornings before.
UPDATE state_changes c SET at = to_timestamp((k.status ->> 'last_change')::bigint)
FROM check_status k WHERE k.host_id = c.host_id AND k.service = c.service;

INSERT INTO state_changes (host_id, service, at, old_state, state, state_type, output)
SELECT h.id, 'SSH', now() - make_interval(hours => v.hours, mins => v.mins), v.old, v.new, v.type, v.output
FROM hosts h CROSS JOIN (VALUES
    (1, 74, 12, 'OK', 'CRITICAL', 'soft', 'CRITICAL: port 22: no answer within 5 s.'),
    (2, 74, 11, 'CRITICAL', 'CRITICAL', 'hard', 'CRITICAL: port 22: no answer within 5 s.'),
    (3, 73, 40, 'CRITICAL', 'OK', 'hard', 'OK: connected in 1.6 ms.'),
    (4, 26, 5, 'OK', 'CRITICAL', 'hard', 'CRITICAL: port 22: connection refused.'),
    (5, 25, 58, 'CRITICAL', 'OK', 'hard', 'OK: connected in 1.3 ms.')
) v (n, hours, mins, old, new, type, output)
WHERE h.name = 'core-sw-01' ORDER BY v.n;

INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at, times_fired)
SELECT host_id, service, CASE state WHEN 'WARNING' THEN 'warning' WHEN 'DOWN' THEN 'disaster' ELSE 'high' END,
       output, at, at, NULL, 1
FROM (SELECT DISTINCT ON (host_id, service) * FROM state_changes ORDER BY host_id, service, at DESC) latest
WHERE state IN ('WARNING', 'CRITICAL', 'DOWN')
UNION ALL
SELECT h.id, 'SSH', 'high', v.output, now() - v.ago, now() - v.ago, now() - v.ago + v.took, v.times
FROM hosts h CROSS JOIN (VALUES
    (interval '74 hours 11 min', interval '31 min', 1, 'CRITICAL: port 22: no answer within 5 s.'),
    (interval '26 hours 5 min', interval '7 min', 2, 'CRITICAL: port 22: connection refused.')
) v (ago, took, times, output)
WHERE h.name = 'core-sw-01';


-- Outages of the last day, and one that was planned, for the Hosts list.
INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at, times_fired)
SELECT h.id, '', 'high', 'No replies (5 sent).', now() - v.ago, now() - v.ago, now() - v.ago + v.took, 1
FROM hosts h JOIN (VALUES
    ('backup-01', interval '19 hours 40 min', interval '11 min'),
    ('backup-01', interval '6 hours 5 min', interval '4 min'),
    ('ahv-04', interval '14 hours', interval '1 hour 50 min')
) v (name, ago, took) ON v.name = h.name;

WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
           VALUES ('New firmware', now() - interval '14 hours 30 min', now() - interval '12 hours', 'Alex Morgan') RETURNING id, starts_at, ends_at),
t AS (INSERT INTO downtime_targets (downtime_id, position, kind, ref_id, name) SELECT d.id, 0, 'host', h.id, h.name FROM d, hosts h WHERE h.name = 'ahv-04')
INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
SELECT d.id, h.id, d.starts_at, d.ends_at FROM d, hosts h WHERE h.name = 'ahv-04';

-- The demo was set up long ago, so that availability has its 30 days.
UPDATE hosts SET created_at = now() - interval '90 days';

-- Problems of its services are symptoms of a host that is down.
UPDATE problems s SET root_id = r.id FROM problems r
WHERE r.host_id = s.host_id AND r.service = '' AND r.closed_at IS NULL AND s.service <> '' AND s.closed_at IS NULL;

-- People heard of the others long ago.
UPDATE problems SET announced = true WHERE root_id IS NULL;

-- What people were told of the worst two; one message did not get there.
WITH told AS (
    INSERT INTO notifications (created_at, kind, problem_id, problem, severity, host_id, host, folder_id, action_id, action, step,
                               recipient, channel_id, channel_kind, channel, address, subject, body, state, attempts, finished_at)
    SELECT p.opened_at + v.after, v.kind, p.id, h.name || CASE p.service WHEN '' THEN ' is down' ELSE ': ' || p.service END, p.severity,
           h.id, h.name, h.folder_id, a.id, a.name, 0, v.recipient, c.id, c.kind, c.name, v.address, 'Alert', 'Alert', v.state, v.tries, p.opened_at + v.after
    FROM problems p JOIN hosts h ON h.id = p.host_id
    CROSS JOIN (SELECT id, name FROM alert_actions ORDER BY id LIMIT 1) a
    CROSS JOIN (SELECT id, kind, name FROM alert_channels ORDER BY id LIMIT 1) c
    CROSS JOIN (VALUES (interval '5 s', 'problem', 'Alex Morgan', 'alex@example.org', 'sent', 1),
                       (interval '6 s', 'problem', 'Sam Rivera', 'sam@old.example.org', 'failed', 4),
                       (interval '30 min', 'repeat', 'Alex Morgan', 'alex@example.org', 'sent', 1)) v (after, kind, recipient, address, state, tries)
    WHERE p.closed_at IS NULL AND p.root_id IS NULL AND p.severity IN ('high', 'disaster')
    ORDER BY p.opened_at + v.after
    RETURNING id, state, finished_at)
INSERT INTO delivery_attempts (notification_id, at, ok, answer, took_ms)
SELECT id, finished_at, state = 'sent', CASE state WHEN 'sent' THEN '250 OK' ELSE '550 No such mailbox.' END, 210 FROM told;

-- One switch is read over SNMP: 24 ports, two uplinks and a VLAN.
UPDATE hosts SET kind = 'network' WHERE name = 'core-sw-02';

INSERT INTO snmp_devices (host_id, profile, description, booted_at, looked_at)
SELECT id, 'generic', 'Example switch, version 2.4.1', now() - interval '41 days 7 hours', now() FROM hosts WHERE name = 'core-sw-02';

INSERT INTO host_inventory (host_id, item, facts)
SELECT id, 'device', '{"vendor": "Ubiquiti", "model": "ES-24-250W", "os": "ExampleOS", "version": "2.4.1", "serial": "EX0002"}' FROM hosts WHERE name = 'core-sw-02';

INSERT INTO host_inventory (host_id, item, facts, first_seen, gone_at)
SELECT h.id, v.item, v.facts::jsonb, now() - interval '40 days', v.gone
FROM hosts h CROSS JOIN (VALUES
    ('Switch', '{"kind": "chassis", "maker": "Ubiquiti", "model": "ES-24-250W", "serial": "EX0002", "version": "2.4.1"}', NULL),
    ('Power supply 1', '{"kind": "power_supply", "model": "PSU-250", "serial": "EX0101"}', NULL),
    ('0/25', '{"kind": "optic", "model": "SFP-10G-SR", "serial": "EX0201"}', NULL),
    ('0/26', '{"kind": "optic", "model": "SFP-10G-LR", "serial": "EX0202"}', now() - interval '3 days')) v (item, facts, gone)
WHERE h.name = 'core-sw-02';

INSERT INTO host_inventory_changes (host_id, item, field, before, after, at)
SELECT h.id, v.item, v.field, v.before, v.after, now() - v.ago
FROM hosts h CROSS JOIN (VALUES
    ('0/26', '', 'SFP-10G-LR, EX0202', NULL, interval '3 days'),
    ('device', 'version', '2.3.9', '2.4.1', interval '20 days')) v (item, field, before, after, ago)
WHERE h.name = 'core-sw-02';

INSERT INTO interfaces (host_id, key, name, long_name, description, if_index, kind, speed_bps, duplex, vlan, admin_status, oper_status)
SELECT h.id, v.name, v.name, v.long, v.description, v.n, v.kind, v.speed, CASE WHEN v.kind = 'physical' THEN 'full' END, v.vlan, v.admin, v.oper
FROM hosts h CROSS JOIN (
    SELECT n, '0/' || n AS name, 'Slot 0 Port ' || n AS long, CASE n WHEN 1 THEN 'Backup server' WHEN 2 THEN 'Camera recorder' ELSE '' END AS description,
           'physical' AS kind, 1000000000 AS speed, 10 AS vlan,
           CASE n WHEN 24 THEN 'down' ELSE 'up' END AS admin, CASE WHEN n <= 17 THEN 'up' ELSE 'down' END AS oper
    FROM generate_series(1, 24) n
    UNION ALL VALUES
    (25, '0/25', 'Slot 0 Port 25', 'Uplink to core-sw-01', 'physical', 10000000000, 1, 'up', 'up'),
    (26, '0/26', 'Slot 0 Port 26', 'Uplink to core-sw-01, second', 'physical', 10000000000, 1, 'up', 'up'),
    (110, 'vlan10', 'VLAN 10', 'Offices', 'virtual', NULL, NULL, 'up', 'up')
) v
WHERE h.name = 'core-sw-02' ORDER BY v.n;

-- It answers, or nothing about its ports would count.
INSERT INTO services (host_id, name, kind, params) SELECT id, 'SNMP answers', 'snmp', '{"part": "answers"}' FROM hosts WHERE name = 'core-sw-02';
INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
SELECT id, 'SNMP answers', 'OK', 'hard', 'OK: answered in 9 ms.', now() - interval '40 seconds', jsonb_build_object('last_change', extract(epoch FROM now() - interval '9 days')::bigint) FROM hosts WHERE name = 'core-sw-02'
ON CONFLICT DO NOTHING;

-- What goes through its ports, now and over the last day.
INSERT INTO device_values (host_id, metric, instance, kind, unit, value, low, high, at)
SELECT i.host_id, m.metric, i.id::text, 'gauge', m.unit, m.value, 0, m.value * 1.6, now() - interval '3 minutes'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
CROSS JOIN LATERAL (SELECT CASE WHEN i.if_index >= 25 THEN 62.0 / (i.if_index - 24) ELSE 9.0 / i.if_index END AS pct) load
CROSS JOIN LATERAL (VALUES
    ('port.in', 'bps', pct / 100 * i.speed_bps), ('port.out', 'bps', pct / 250 * i.speed_bps),
    ('port.in_used', '%', pct), ('port.out_used', '%', pct / 2.5),
    ('port.in_errors', '/s', CASE i.if_index WHEN 2 THEN 0.4 WHEN 26 THEN 0.7 ELSE 0 END), ('port.out_errors', '/s', 0)) m (metric, unit, value)
WHERE h.name = 'core-sw-02' AND i.kind = 'physical' AND i.oper_status = 'up'
UNION ALL
-- The optics of the uplinks, one of them with too little light, and the
-- power that some ports give.
SELECT i.host_id, m.metric, i.id::text, 'gauge', m.unit, m.value, m.value, m.value, now() - interval '3 minutes'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
CROSS JOIN LATERAL (VALUES
    ('port.light_in', 'dBm', CASE i.if_index WHEN 25 THEN -6.1 ELSE -17.3 END), ('port.light_in_low', 'dBm', -14.4), ('port.light_in_high', 'dBm', 0.5),
    ('port.light_out', 'dBm', -2.4), ('port.light_out_low', 'dBm', -8.2), ('port.light_out_high', 'dBm', 0.5),
    ('port.optic_temp', 'C', 41.5), ('port.optic_temp_low', 'C', -5), ('port.optic_temp_high', 'C', 75)) m (metric, unit, value)
WHERE h.name = 'core-sw-02' AND i.if_index IN (25, 26)
UNION ALL
-- The kinds of errors of the port with too little light.
SELECT i.host_id, m.metric, i.id::text, 'gauge', '/s', m.value, 0, m.value * 2, now() - interval '3 minutes'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
CROSS JOIN LATERAL (VALUES ('port.err_symbol', 0.65), ('port.err_crc', 0.048), ('port.err_long', 0), ('port.err_other', 0.002)) m (metric, value)
WHERE h.name = 'core-sw-02' AND i.if_index = 26
UNION ALL
SELECT i.host_id, 'port.poe_power', i.id::text, 'gauge', 'W', 3.2 + i.if_index * 0.7, 0, 15.4, now() - interval '3 minutes'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
WHERE h.name = 'core-sw-02' AND i.if_index BETWEEN 3 AND 9
UNION ALL
SELECT h.id, v.metric, v.instance, 'gauge', v.unit, v.value, v.low, v.high, now() - interval '1 minute'
FROM hosts h CROSS JOIN (VALUES
    ('cpu_pct', '', '%', 14, 9, 38), ('memory_pct', '', '%', 41, 40, 43),
    ('temperature', 'Temp 1', 'C', 39, 36, 41), ('temperature', 'Temp 2', 'C', 34, 33, 36)) v (metric, instance, unit, value, low, high)
WHERE h.name = 'core-sw-02';

INSERT INTO series (host_id, service, metric, instance, kind, unit)
SELECT host_id, '@device', metric, instance, 'gauge', unit FROM device_values WHERE kind = 'gauge' AND metric !~ '^port\.(light|optic)_.*_(low|high)$';

INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', v.value * (1 + 0.5 * sin(n / 31.0 + s.id))
FROM series s JOIN device_values v ON v.host_id = s.host_id AND v.metric = s.metric AND v.instance = s.instance
CROSS JOIN generate_series(0, 287) n
WHERE s.service = '@device';

-- An uplink for longer, for its months.
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', v.value * (1 + 0.5 * sin(n / 31.0 + s.id))
FROM series s JOIN device_values v ON v.host_id = s.host_id AND v.metric = s.metric AND v.instance = s.instance
JOIN interfaces i ON i.id::text = s.instance AND i.name = '0/25'
CROSS JOIN generate_series(288, 6900) n
WHERE s.service = '@device' AND s.metric IN ('port.in', 'port.out');

-- What is on its ports: two uplinks as one, an access point nobody watches,
-- a phone, and a switch that is gone.
INSERT INTO interfaces (host_id, key, name, long_name, description, if_index, kind, speed_bps, admin_status, oper_status)
SELECT id, '3/1', '3/1', 'Link Aggregate 1', 'To the core', 201, 'bundle', 20000000000, 'up', 'up' FROM hosts WHERE name = 'core-sw-02';

UPDATE interfaces i SET bundle_id = b.id FROM interfaces b
WHERE b.host_id = i.host_id AND b.name = '3/1' AND i.if_index IN (25, 26);

UPDATE interfaces i SET role = v.role, role_reason = v.reason
FROM (VALUES (25, 'uplink', 'Part of 3/1. Connected to core-sw-01, port 0/25 (LLDP)'), (26, 'uplink', 'Part of 3/1. Connected to core-sw-01, port 0/26 (LLDP)'),
             (201, 'uplink', 'Connected to core-sw-01 (LLDP)'), (3, 'access_point', 'Connected to ap-hq-12, port eth0 (LLDP)'),
             (4, 'phone', 'Connected to SEP001122334455, port Port 1 (CDP)')) v (n, role, reason)
WHERE i.if_index = v.n AND i.host_id = (SELECT id FROM hosts WHERE name = 'core-sw-02');

INSERT INTO neighbors (host_id, interface_id, protocol, key, name, port, description, address, kind, peer_id, first_seen, last_seen, gone_at)
SELECT i.host_id, i.id, v.protocol, v.name, v.name, v.port, v.what, v.address::inet, v.kind, p.id, now() - interval '40 days', now() - v.ago, CASE WHEN v.name = 'old-sw-07' THEN now() - v.ago END
FROM (VALUES
    (25, 'lldp', 'core-sw-01', '0/25', 'Example switch', '10.20.0.2', 'switch', interval '1 minute'),
    (25, 'cdp', 'core-sw-01', '0/25', 'Example ES-24', '10.20.0.2', 'switch', interval '1 minute'),
    (26, 'lldp', 'core-sw-01', '0/26', 'Example switch', '10.20.0.2', 'switch', interval '1 minute'),
    (3, 'lldp', 'ap-hq-12', 'eth0', 'Example access point', '10.20.30.12', 'access_point', interval '1 minute'),
    (4, 'cdp', 'SEP001122334455', 'Port 1', 'Example IP phone', '10.20.50.21', 'phone', interval '1 minute'),
    (18, 'lldp', 'nvr-hq-01', 'eth0', 'Example recorder', '10.20.30.40', 'other', interval '3 hours'),
    (5, 'cdp', 'old-sw-07', 'Gi0/24', 'Example 2960', '10.20.4.77', 'switch', interval '9 days')) v (n, protocol, name, port, what, address, kind, ago)
JOIN hosts h ON h.name = 'core-sw-02' JOIN interfaces i ON i.host_id = h.id AND i.if_index = v.n
LEFT JOIN hosts p ON p.name = v.name;

-- What it offers to be watched: a second sensor that is new since yesterday.
INSERT INTO device_offers (host_id, metric, instance, name, recommend, is_new, first_seen)
SELECT h.id, v.metric, v.instance, v.name, v.recommend, v.metric = 'temperature' AND v.instance = 'Temp 2', now() - interval '1 day'
FROM hosts h CROSS JOIN (VALUES ('cpu_pct', '', 'CPU', 'watch'), ('memory_pct', '', 'Memory', 'watch'),
    ('temperature', 'Temp 1', 'Temperature Temp 1', 'watch'), ('temperature', 'Temp 2', 'Temperature Temp 2', 'watch')) v (metric, instance, name, recommend)
WHERE h.name = 'core-sw-02';

-- One UPS is read over SNMP and has many checks.
UPDATE hosts SET kind = 'ups' WHERE name = 'ups-hq-b';
INSERT INTO snmp_devices (host_id, profile, description, booted_at, looked_at)
SELECT id, 'ups', 'Example UPS', now() - interval '63 days 4 hours', now() FROM hosts WHERE name = 'ups-hq-b';
INSERT INTO host_inventory (host_id, item, facts)
SELECT id, 'device', '{"vendor": "Example", "model": "PowerRack 1500", "version": "20.2.1", "serial": "EX0031", "location": "HQ, server room"}' FROM hosts WHERE name = 'ups-hq-b';
INSERT INTO device_values (host_id, metric, instance, kind, unit, value, low, high, at)
SELECT h.id, v.metric, '', 'gauge', v.unit, v.value, v.low, v.high, now() - interval '1 minute' FROM hosts h CROSS JOIN (VALUES
 ('battery_charge', '%', 100, 98, 100), ('battery_minutes', 'min', 17, 16, 19), ('ups_load', '%', 37, 31, 44), ('input_voltage', 'V', 121, 118, 123), ('temperature', 'C', 27, 25, 29)) v (metric, unit, value, low, high) WHERE h.name = 'ups-hq-b';
INSERT INTO device_values (host_id, metric, instance, kind, text, at) SELECT id, 'power_source', '', 'text', 'On utility power', now() FROM hosts WHERE name = 'ups-hq-b';
INSERT INTO series (host_id, service, metric, instance, kind, unit)
SELECT host_id, '@device', metric, instance, 'gauge', unit FROM device_values v JOIN hosts h ON h.id = v.host_id WHERE v.kind = 'gauge' AND h.name = 'ups-hq-b';
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', CASE s.metric WHEN 'battery_charge' THEN 100 - greatest(0, 30 - abs(n - 150)) * 0.6 WHEN 'input_voltage' THEN 121 + sin(n / 13.0) + random() ELSE v.value * (1 + 0.12 * sin(n / 31.0 + s.id) + random() * 0.05) END
FROM series s JOIN device_values v ON v.host_id = s.host_id AND v.metric = s.metric AND v.instance = s.instance JOIN hosts h ON h.id = s.host_id
CROSS JOIN generate_series(0, 287) n WHERE s.service = '@device' AND h.name = 'ups-hq-b';
INSERT INTO services (host_id, name, kind, params) SELECT h.id, v.n, 'snmp', CASE v.n WHEN 'SNMP answers' THEN '{"part": "answers"}'::jsonb ELSE jsonb_build_object('part','health','metric',v.n,'instance','') END FROM hosts h CROSS JOIN (VALUES ('SNMP answers'),('Power'),('Battery'),('Battery charge'),('Battery minutes left'),('Battery temperature'),('Load'),('Input voltage'),('Output voltage'),('Self-test'),('Uptime')) v (n) WHERE h.name = 'ups-hq-b';
INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
SELECT h.id, v.n, 'OK', 'hard', v.o, now() - interval '40 seconds', jsonb_build_object('last_change', extract(epoch FROM now() - interval '9 days')::bigint) FROM hosts h CROSS JOIN (VALUES
 ('SNMP answers','OK: answered in 12 ms.'),('Power','OK: On utility power.'),('Battery','OK: The battery is fine.'),('Battery charge','OK: 100 % (warning below 50 %).'),('Battery minutes left','OK: 17 min (warning below 10 min).'),('Battery temperature','OK: 27 °C (warning at 40 °C).'),('Load','OK: 37 % (warning at 80 %).'),('Input voltage','OK: 121 V.'),('Output voltage','OK: 121 V.'),('Self-test','OK: The last test passed.'),('Uptime','OK: 63 days.')) v (n, o) WHERE h.name = 'ups-hq-b'
ON CONFLICT DO NOTHING;

-- A printer that is low on one color, read over SNMP.
UPDATE hosts SET kind = 'printer' WHERE name = 'print-hq-01';
INSERT INTO snmp_devices (host_id, profile, description, booted_at, looked_at)
SELECT id, 'printer', 'Example color printer', now() - interval '12 days 3 hours', now() FROM hosts WHERE name = 'print-hq-01';
INSERT INTO host_inventory (host_id, item, facts)
SELECT id, 'device', '{"vendor": "Example", "model": "ColorJet 4500", "serial": "EX4500", "location": "HQ, second floor"}' FROM hosts WHERE name = 'print-hq-01';
INSERT INTO device_values (host_id, metric, instance, label, kind, unit, value, low, high, at)
SELECT h.id, v.metric, v.instance, v.instance, 'gauge', v.unit, v.value, v.value, v.value + 1, now() - interval '1 minute' FROM hosts h CROSS JOIN (VALUES
 ('page_count', '', 'pages', 48213), ('supply_pct', 'Black toner', '%', 62), ('supply_pct', 'Cyan toner', '%', 48), ('supply_pct', 'Magenta toner', '%', 8),
 ('supply_pct', 'Yellow toner', '%', 55), ('supply_pct', 'Drum', '%', 71)) v (metric, instance, unit, value) WHERE h.name = 'print-hq-01';
INSERT INTO device_values (host_id, metric, instance, label, kind, text, at)
SELECT h.id, v.metric, v.instance, v.instance, 'text', v.text, now() FROM hosts h CROSS JOIN (VALUES
 ('printer_state', '', 'A paper tray is empty, Paper is low'), ('supply_pct', 'Room for waste toner', 'Some left')) v (metric, instance, text) WHERE h.name = 'print-hq-01';
INSERT INTO series (host_id, service, metric, instance, kind, unit)
SELECT host_id, '@device', metric, instance, 'gauge', unit FROM device_values v JOIN hosts h ON h.id = v.host_id WHERE v.kind = 'gauge' AND h.name = 'print-hq-01';
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', v.value - CASE s.metric WHEN 'page_count' THEN n * 2 ELSE -n / 100 END
FROM series s JOIN device_values v ON v.host_id = s.host_id AND v.metric = s.metric AND v.instance = s.instance JOIN hosts h ON h.id = s.host_id
CROSS JOIN generate_series(0, 287) n WHERE s.service = '@device' AND h.name = 'print-hq-01';
INSERT INTO series (host_id, service, metric, kind, unit) SELECT h.id, '', m.metric, 'gauge', m.unit FROM hosts h CROSS JOIN (VALUES ('rtt_avg', 'ms'), ('loss', '%')) m (metric, unit) WHERE h.name = 'print-hq-01' ON CONFLICT DO NOTHING;
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', CASE s.metric WHEN 'rtt_avg' THEN 3 + sin(n / 17.0) + random() ELSE 0 END
FROM series s JOIN hosts h ON h.id = s.host_id CROSS JOIN generate_series(0, 287) n WHERE s.service = '' AND h.name = 'print-hq-01' ON CONFLICT DO NOTHING;
INSERT INTO services (host_id, name, kind, params) SELECT h.id, v.n, 'snmp', jsonb_build_object('part', 'health', 'metric', v.m, 'instance', v.i)
FROM hosts h CROSS JOIN (VALUES ('Printer', 'printer_state', ''), ('Black toner', 'supply_pct', 'Black toner'), ('Cyan toner', 'supply_pct', 'Cyan toner'), ('Magenta toner', 'supply_pct', 'Magenta toner'),
 ('Yellow toner', 'supply_pct', 'Yellow toner'), ('Drum', 'supply_pct', 'Drum')) v (n, m, i) WHERE h.name = 'print-hq-01';

-- The lines of HQ, plugged in on core-sw-02.
INSERT INTO circuits (folder_id, name, provider, reference, phone, used_for, down_bps, up_bps, interface_id, leads_to)
SELECT h.folder_id, v.name, v.provider, v.reference, v.phone, v.used, v.down, v.up, i.id,
       (SELECT f.id FROM folders f WHERE v.name LIKE '% to ' || f.name AND f.is_site)
FROM hosts h JOIN (VALUES
    ('Fiber', 'Provider A', '0000-A', '555-0100', 'primary', 1000000000, 1000000000, '0/5'),
    ('Cable', 'Provider B', '0000-B', '555-0101', 'backup', 500000000, 50000000, '0/6'),
    ('Dark fiber to Annex', '', '', '', 'primary', NULL, NULL, '0/25'),
    ('Radio link to Annex', '', '', '', 'backup', 500000000, NULL, '0/20')) v (name, provider, reference, phone, used, down, up, port) ON true
JOIN interfaces i ON i.host_id = h.id AND i.name = v.port
WHERE h.name = 'core-sw-02';

-- What is in its MAC table, also what does not say who it is: some alone on
-- their ports, some on Wi-Fi, some behind a switch that tells nothing, and
-- two that only have an address.
CREATE TEMP TABLE on_ports AS SELECT * FROM (VALUES
    (1, '0002a5:10:20:01', '10.20.30.31', 'print-hq-02.example.org', NULL, 30),
    (2, '00065b:10:20:02', '10.20.50.32', 'pc-front-desk.example.org', 'PC-FRONT-DESK', 50),
    (3, '020000:10:20:03', '10.20.30.12', NULL, NULL, 30),
    (3, '020000:10:21:01', '10.20.60.101', NULL, NULL, 60),
    (3, '00065b:10:21:02', '10.20.60.102', 'laptop-14.example.org', NULL, 60),
    (3, '020000:10:21:03', '10.20.60.103', NULL, NULL, 60),
    (4, '001122:33:44:55', '10.20.50.21', NULL, NULL, 50),
    (4, '000874:10:20:04', '10.20.50.34', NULL, 'PC-PAYROLL-2', 50),
    (6, '0009dc:10:20:06', '10.20.30.36', NULL, NULL, 30),
    (7, '000883:10:20:07', NULL, NULL, NULL, 30),
    (8, '000144:10:20:08', '10.20.61.38', 'backup-hq-01.example.org', NULL, 61)) v (port, mac, address, dns, netbios, vlan)
UNION ALL
SELECT 9, '00065b:10:22:' || lpad(n::text, 2, '0'), '10.20.50.' || 60 + n, 'pc-shop-' || lpad(n::text, 2, '0') || '.example.org', NULL, 50 FROM generate_series(1, 11) n;
UPDATE on_ports SET mac = regexp_replace(mac, '^(..)(..)(..)', '\1:\2:\3');

INSERT INTO mac_stays (host_id, interface_id, vlan, mac, since)
SELECT i.host_id, i.id, p.vlan, p.mac::macaddr, now() - p.port * interval '3 days' FROM on_ports p
JOIN interfaces i ON i.if_index = p.port AND i.host_id = (SELECT id FROM hosts WHERE name = 'core-sw-02');
INSERT INTO table_reads (host_id, kind, vlan, at)
SELECT id, 'mac', vlan, now() - interval '2 minutes' FROM hosts CROSS JOIN (SELECT DISTINCT vlan FROM on_ports) v WHERE name = 'core-sw-02'
UNION ALL SELECT id, 'arp', 0, now() - interval '2 minutes' FROM hosts WHERE name = 'core-sw-02';
INSERT INTO arp_stays (host_id, address, mac, since)
SELECT h.id, a.address::inet, a.mac::macaddr, now() - interval '2 days'
FROM (SELECT address, mac FROM on_ports WHERE address IS NOT NULL
      UNION ALL VALUES ('10.20.70.9', '00:08:02:10:23:01'), ('10.20.70.10', '02:00:00:10:23:02')) a CROSS JOIN hosts h WHERE h.name = 'core-sw-02';
INSERT INTO station_names (address, dns, netbios, asked_at)
SELECT address::inet, dns, netbios, now() FROM on_ports WHERE address IS NOT NULL;
DROP TABLE on_ports;

-- The cables between the network devices, for the network map. The one to
-- the annex is busy, and what is behind its switch is cut off.
INSERT INTO interfaces (host_id, key, name, description, if_index, kind, speed_bps, admin_status, oper_status, role)
SELECT h.id, v.name, v.name, v.description, v.n, 'physical', v.speed, 'up', v.oper, v.role
FROM (VALUES
    ('fw-hq-01', 1, 'wan1', 'Provider A', 1000000000, 'up', 'wan'), ('fw-hq-01', 2, 'lan1', 'To the core', 10000000000, 'up', 'network_link'),
    ('core-sw-01', 1, '0/1', 'Firewall', 10000000000, 'up', 'uplink'), ('core-sw-01', 2, '0/2', 'Annex', 1000000000, 'up', 'network_link'),
    ('core-sw-01', 25, '0/25', 'core-sw-02', 10000000000, 'up', 'network_link'), ('core-sw-01', 26, '0/26', 'core-sw-02, second', 10000000000, 'up', 'network_link'),
    ('annex-dist-01', 1, '0/1', 'HQ', 1000000000, 'unknown', 'uplink'), ('annex-dist-01', 2, '0/2', 'Second floor', 1000000000, 'unknown', 'network_link'),
    ('annex-acc-01', 1, '0/1', 'annex-dist-01', 1000000000, 'unknown', 'uplink'), ('annex-acc-01', 9, '0/9', 'Room 12', 1000000000, 'unknown', 'access')) v (host, n, name, description, speed, oper, role)
JOIN hosts h ON h.name = v.host;

INSERT INTO device_values (host_id, metric, instance, kind, unit, value, low, high, at)
SELECT i.host_id, m.metric, i.id::text, 'gauge', m.unit, m.value, 0, m.value * 1.6, now() - interval '1 minute'
FROM interfaces i JOIN hosts h ON h.id = i.host_id
JOIN (VALUES ('fw-hq-01', 'wan1', 0.74, 0.12), ('core-sw-01', '0/1', 0.08, 0.03)) load (host, port, coming, going) ON load.host = h.name AND load.port = i.name
CROSS JOIN LATERAL (VALUES ('port.in', 'bps', i.speed_bps * load.coming), ('port.out', 'bps', i.speed_bps * load.going), ('port.errors', '/s', 0)) m (metric, unit, value);

INSERT INTO links (a_host_id, a_port_id, b_host_id, b_port_id, basis, sources, by_person, hidden, first_seen, last_seen, faded)
SELECT a.host_id, a.id, b.host_id, b.id, v.basis, v.sources, false, false, now() - interval '40 days', now() - interval '1 minute', false
FROM (VALUES
    ('core-sw-01', '0/1', 'fw-hq-01', 'lan1', 'one_end', '{lldp}'::text[]),
    ('core-sw-01', '0/25', 'core-sw-02', '0/25', 'both_ends', '{lldp,cdp}'), ('core-sw-01', '0/26', 'core-sw-02', '0/26', 'both_ends', '{lldp}'),
    ('core-sw-01', '0/2', 'annex-dist-01', '0/1', 'both_ends', '{lldp}'), ('annex-dist-01', '0/2', 'annex-acc-01', '0/1', 'worked_out', '{mac_table}')) v (host, port, to_host, to_port, basis, sources)
JOIN hosts ha ON ha.name = v.host JOIN interfaces a ON a.host_id = ha.id AND a.name = v.port
JOIN hosts hb ON hb.name = v.to_host JOIN interfaces b ON b.host_id = hb.id AND b.name = v.to_port;

-- core-sw-01 has what is behind core-sw-02 too, on the link to it. The laptop
-- on Wi-Fi was in the annex last week, and the PC at the front desk moved.
INSERT INTO mac_stays (host_id, interface_id, vlan, mac, since, until)
SELECT i.host_id, i.id, v.vlan, v.mac::macaddr, now() - v.since::interval, now() - v.until::interval
FROM (VALUES
    ('core-sw-01', '0/25', 50, '00:06:5b:10:20:02', '6 days', NULL), ('core-sw-01', '0/25', 60, '00:06:5b:10:21:02', '9 days', NULL),
    ('core-sw-01', '0/2', 50, '00:06:5b:10:20:02', '20 days', '6 days 2 hours'),
    ('annex-dist-01', '0/2', 50, '00:06:5b:10:20:02', '20 days', '6 days 2 hours'),
    ('annex-acc-01', '0/9', 50, '00:06:5b:10:20:02', '20 days', '6 days 2 hours')) v (host, port, vlan, mac, since, until)
JOIN hosts h ON h.name = v.host JOIN interfaces i ON i.host_id = h.id AND i.name = v.port;
-- The patch list (migration 0153).
INSERT INTO wall_jacks (interface_id, room, jack)
SELECT i.id, v.room, v.jack FROM (VALUES
    ('core-sw-02', '0/2', 'Room 101', '1A-02'), ('core-sw-02', '0/4', 'Room 118', '1A-04'), ('core-sw-02', '0/6', 'Room 118', '1A-06'),
    ('core-sw-02', '0/9', 'Shop', '1C-01'), ('core-sw-02', '0/12', 'Room 122', '1A-12'), ('annex-acc-01', '0/9', 'Room 214', '2B-17')) v (host, port, room, jack)
JOIN hosts h ON h.name = v.host JOIN interfaces i ON i.host_id = h.id AND i.name = v.port;

INSERT INTO table_reads (host_id, kind, vlan, at)
SELECT id, 'mac', vlan, now() - interval '3 minutes' FROM hosts, (VALUES (50), (60)) v (vlan) WHERE name = 'core-sw-01';
INSERT INTO arp_stays (host_id, address, mac, since, until)
SELECT id, '10.20.90.12', '00:06:5b:10:20:02', now() - interval '20 days', now() - interval '6 days 2 hours' FROM hosts WHERE name = 'fw-hq-01';

-- What the nightly scan found: a switch, a server, a camera and more to come.
INSERT INTO scans (name, method, ranges, exclusions, policy_id, repeat, at_time, weekday, every_hours, next_at)
SELECT v.name, v.method, v.ranges, v.exclusions, p.id, v.repeat, v.at_time, v.weekday, v.every_hours, now() + v.next::interval
FROM (VALUES
    ('Nightly: all offices', 'every', '{10.20.0.0/17}'::text[], '{10.20.70.0/24,10.20.71.0/24}'::text[], 'Office', 'daily', '02:00'::time, NULL::int, NULL::int, '9 hours'),
    ('Data center', 'every', '{10.20.60.0/22}', '{}', 'Servers', 'weekly', '03:00', 7, NULL, '3 days'),
    ('Around the core', 'neighbors', '{10.20.0.0/16}', '{}', 'Network devices', 'hours', NULL, NULL, 6, '2 hours')) v (name, method, ranges, exclusions, policy, repeat, at_time, weekday, every_hours, next)
JOIN detection_policies p ON p.name = v.policy;
INSERT INTO scan_runs (scan_id, state, plan, total, position, answered, known, found, queued_at, started_at, ended_at)
SELECT id, 'done', '{}', 32256, 32256, 47, 36, 9, now() - interval '9 hours', now() - interval '9 hours', now() - interval '8 hours 53 minutes' FROM scans WHERE name = 'Nightly: all offices';
INSERT INTO found_devices (address, mac, dns, facts, kind, profile, services, checks, via, folder_id, scan_id, first_seen, last_seen, ignored_at, ignored_by, ignored_why)
SELECT v.address::inet, v.mac::macaddr, v.dns, v.facts::jsonb, v.kind, v.profile, v.services::text[],
    (SELECT jsonb_agg(jsonb_build_object('name', c, 'kind', CASE c WHEN 'Ping' THEN 'icmp' ELSE 'snmp' END, 'params', CASE c WHEN 'Ping' THEN '{}'::jsonb WHEN 'SNMP answers' THEN '{"part": "answers"}' WHEN 'Restarted' THEN '{"part": "restart"}' ELSE jsonb_build_object('part', 'health', 'metric', lower(replace(c, ' ', '_')), 'instance', '') END)) FROM unnest(v.checks::text[]) c),
    v.via::text[], f.id, s.id, now() - interval '9 hours', now() - interval '9 hours',
    CASE WHEN v.why IS NOT NULL THEN now() - interval '2 days' END, CASE WHEN v.why IS NOT NULL THEN 'alex' ELSE '' END, coalesce(v.why, '')
FROM (VALUES
    ('10.20.40.14', '00:06:5b:10:40:14', NULL, '{"name":"annex-acc-04","vendor":"Cisco","model":"C9200L-24P","os":"IOS XE","version":"17.9","serial":"EXAMPLE0414"}', 'network', NULL, '{snmp,ssh}', '{Ping,"SNMP answers",Restarted,CPU,"Memory used","Power supply",Fan,Temperature}', '{ping,snmp,lldp}', 'Annex', NULL),
    ('10.20.10.57', '00:06:5b:10:10:57', 'app-07.example.org', '{"web":"Time clock"}', 'device', NULL, '{https,rdp}', '{Ping}', '{ping}', 'HQ', NULL),
    ('10.20.10.88', '00:06:5b:10:10:88', NULL, '{}', 'device', NULL, '{http}', '{Ping}', '{ping,arp}', 'HQ', NULL),
    ('10.20.0.33', '00:06:5b:10:00:33', NULL, '{"name":"ups-hq-02","vendor":"Eaton","model":"5PX 3000"}', 'ups', NULL, '{snmp}', '{Ping,"SNMP answers","Battery charge","Output load"}', '{ping,snmp}', 'HQ', NULL),
    ('10.20.10.99', '00:06:5b:10:10:99', NULL, '{"ssh":"dropbear_2022.83"}', 'device', NULL, '{ssh}', '{Ping}', '{ping}', 'HQ', 'Test bench')) v (address, mac, dns, facts, kind, profile, services, checks, via, folder, why)
JOIN folders f ON f.name = v.folder JOIN scans s ON s.name = 'Nightly: all offices';

-- Rules that add found devices by themselves, and what they added.
INSERT INTO auto_add_rules (name, ranges, maker, name_like, folder_id, daily_limit)
SELECT 'Annex switches', '{10.20.40.0/24}', 'Cisco', 'annex-*', id, 10 FROM folders WHERE name = 'Annex';
INSERT INTO auto_add_rules (name, enabled, maker) VALUES ('UPSes', false, 'Eaton');
INSERT INTO auto_added (rule_id, rule_name, host_id, host_name, address, added_at)
SELECT r.id, r.name, h.id, h.name, h.address, now() - interval '9 hours' FROM auto_add_rules r, hosts h
WHERE r.name = 'Annex switches' AND h.name IN ('annex-acc-01', 'annex-dist-01');

-- Certificates that the scan of the data center found.
UPDATE scans SET certificates = true WHERE name = 'Data center';
INSERT INTO found_certificates (address, port, name, subject, issuer, names, not_after, key, weak, self_signed, problem, scan_id, first_seen, last_seen)
SELECT v.address::inet, v.port, v.name, v.name, v.issuer, ARRAY[v.name], now() + v.ends::interval, v.key, v.weak::text[], v.self, v.problem, s.id, now() - interval '4 days', now() - interval '4 days'
FROM (VALUES
    ('10.20.10.57', 443, 'app-07.example.org', 'app-07.example.org', '-12 days', 'RSA 2048', '{}', true, 'the certificate has expired'),
    ('10.20.0.33', 443, 'ups-hq-02', 'ups-hq-02', '9 days 3 hours', 'RSA 1024', '{"an RSA key of 1024 bits (2048 or more is safe)"}', true, 'the handshake failed: the peer has a weak key'),
    ('10.20.10.88', 8443, 'door-control.example.org', 'Example Internal CA', '24 days 3 hours', 'RSA 2048', '{}', false, 'not signed by a trusted authority')) v (address, port, name, issuer, ends, key, weak, self, problem)
JOIN scans s ON s.name = 'Data center';
INSERT INTO found_certificates (address, port, name, subject, issuer, names, not_after, key, weak, self_signed, problem, scan_id, first_seen, last_seen)
SELECT h.address, 443, h.name || '.example.org', h.name || '.example.org', 'Example Internal CA', ARRAY[h.name || '.example.org'], now() + row_number() OVER (ORDER BY h.id) * interval '61 days', 'EC 256', '{}', false, NULL, s.id, now() - interval '4 days', now() - interval '4 days'
FROM (SELECT * FROM hosts WHERE address IS NOT NULL ORDER BY id LIMIT 6) h JOIN scans s ON s.name = 'Data center';

-- What people ran with the network tools, one of each.
INSERT INTO tool_runs (tool, status, user_id, user_name, target, address, host_id, options, found, summary, started_at, finished_at)
SELECT v.tool, 'done', u.id, u.username, v.target, v.address::inet, h.id, v.options::jsonb, v.found::jsonb, v.summary, now() - v.ago::interval, now() - v.ago::interval + interval '20 seconds'
FROM (VALUES
    ('certificate', 'www.example.org', '192.0.2.80', '{"port":443}', '3 days',
     '{"kind":"certificate","certificate":{"name":"www.example.org","problem":"It expired 12 days ago.","protocol":"TLS 1.3","ms":38,"subject":"www.example.org","issuer":"Example CA R3","names":["www.example.org","example.org"],"not_before":1757894400,"not_after":1765670400,"key":"EC 256","signature":"ECDSA with SHA-256","weak":[],"sent":2}}', 'It expired 12 days ago.'),
    ('dns', 'www.example.org', NULL, '{"record":"A"}', '2 days', '{"kind":"dns","name":"www.example.org","answers":["192.0.2.80","192.0.2.81"],"ms":4.2}', '192.0.2.80, 192.0.2.81'),
    ('ports', 'web-01', '10.20.62.10', '{"ports":"22, 80, 443, 3389"}', '26 hours',
     '{"kind":"ports","asked":4,"ports":[{"port":22,"state":"open","ms":1.1},{"port":80,"state":"open","ms":1.3},{"port":443,"state":"closed","ms":1.2},{"port":3389,"state":"silent","ms":null}]}', '2 of 4 open: 22, 80'),
    ('traceroute', 'annex-fs-01', '10.20.41.5', '{"with":"icmp"}', '5 hours',
     '{"kind":"path","reached":true,"rounds":0,"asked":0,"names":{},"steps":[{"number":1,"addresses":["10.20.0.2"],"times_ms":[0.6,0.5,0.5]},{"number":2,"addresses":["10.20.40.2"],"times_ms":[2.4,2.2,2.3]},{"number":3,"addresses":["10.20.41.5"],"times_ms":[2.9,2.7,2.8]}]}', 'Reached in 3 steps, 2.8 ms'),
    ('mtr', 'www.example.org', '192.0.2.80', '{"count":10,"every_ms":1000,"with":"icmp"}', '3 hours',
     '{"kind":"path","reached":true,"rounds":10,"asked":10,"names":{"198.51.100.1":"gw.isp.example.net","192.0.2.80":"www.example.org"},"steps":[{"number":1,"addresses":["10.20.0.1"],"times_ms":[0.5,0.4,0.5,0.6,0.5,0.4,0.5,0.5,0.6,0.5]},{"number":2,"addresses":["198.51.100.1"],"times_ms":[4.1,null,4.4,null,4.0,4.2,null,4.6,4.3,null]},{"number":3,"addresses":[],"times_ms":[null,null,null,null,null,null,null,null,null,null]},{"number":4,"addresses":["203.0.113.9","203.0.113.13"],"times_ms":[9.8,10.2,null,9.9,11.4,10.0,9.7,10.1,14.8,10.3]},{"number":5,"addresses":["192.0.2.80"],"times_ms":[10.9,11.3,null,11.0,12.5,11.1,10.8,null,15.9,11.4]}]}', 'Reached in 5 steps, 12 ms'),
    ('ping', 'core-sw-01', '10.20.0.2', '{"count":20,"every_ms":1000,"size":56}', '1 hour',
     '{"kind":"ping","asked":20,"answers":[{"n":1,"ms":0.9},{"n":2,"ms":0.8},{"n":3,"ms":1.1},{"n":4,"ms":0.9},{"n":5,"ms":4.6},{"n":6,"ms":0.8},{"n":7,"ms":null},{"n":8,"ms":1.0},{"n":9,"ms":0.9},{"n":10,"ms":0.8},{"n":11,"ms":0.9},{"n":12,"ms":1.2},{"n":13,"ms":0.9},{"n":14,"ms":2.7},{"n":15,"ms":0.8},{"n":16,"ms":0.9},{"n":17,"ms":1.0},{"n":18,"ms":0.9},{"n":19,"ms":0.8},{"n":20,"ms":0.9}]}', '19 of 20 answered, 1.2 ms')) v (tool, target, address, options, ago, found, summary)
CROSS JOIN (SELECT id, username FROM users ORDER BY id LIMIT 1) u LEFT JOIN hosts h ON h.name = v.target
ORDER BY v.ago::interval DESC;

-- Latency targets (Visualize > Latency): a calm fiber line, a cable line that
-- is busy in the day and lost packets for a while, and a server far away.
CREATE TEMP TABLE targets AS SELECT h.id AS host_id, v.* FROM (VALUES
    ('Provider A router', '198.51.100.1', 'Fiber', 4.2, 0.6),
    ('Provider B router', '203.0.113.1', 'Cable', 14.0, 9.0),
    ('Cloud backup', 'backup.example.org', NULL, 38.0, 4.0)) v (name, target, circuit, ms, spread) JOIN hosts h ON h.name = 'fw-hq-01';
INSERT INTO services (host_id, name, kind, params)
SELECT t.host_id, t.name, 'latency', jsonb_strip_nulls(jsonb_build_object('target', t.target, 'circuit', (SELECT id FROM circuits c WHERE c.name = t.circuit))) FROM targets t;
INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
SELECT host_id, name, 'OK', 'hard', 'OK: 20 of 20 replies, typically ' || ms || ' ms.', now(), jsonb_build_object('last_change', extract(epoch FROM now())::bigint - 86400 * 9) FROM targets;
INSERT INTO series (host_id, service, metric, kind, unit)
SELECT t.host_id, t.name, m.metric, 'gauge', m.unit FROM targets t CROSS JOIN (VALUES ('loss', '%'), ('rtt_min', 'ms'), ('rtt_median', 'ms'), ('rtt_max', 'ms'), ('jitter', 'ms')) m (metric, unit);
INSERT INTO metrics (series_id, at, value)
SELECT s.id, date_trunc('minute', now()) - n * interval '1 minute',
       CASE s.metric WHEN 'loss' THEN CASE WHEN t.name = 'Provider B router' AND n BETWEEN 300 AND 345 THEN 5 * (1 + (n * 7) % 5) WHEN t.name = 'Cloud backup' AND n = 700 THEN 5 ELSE 0 END
            WHEN 'jitter' THEN round((t.spread * busy * 0.3)::numeric, 2)
            ELSE round((t.ms + t.spread * busy * CASE s.metric WHEN 'rtt_min' THEN 0 WHEN 'rtt_median' THEN 0.3 ELSE 1 + random() * 0.5 END)::numeric, 2) END
FROM series s JOIN targets t ON t.host_id = s.host_id AND t.name = s.service
CROSS JOIN generate_series(1, 1439) n CROSS JOIN LATERAL (SELECT 0.35 + 0.65 * (1 + sin(n / 230.0)) / 2 + 0.1 * sin(n / 13.0) AS busy) b;

-- VPN tunnels of the firewall: two up, one down that somebody watches, and a
-- backup that only comes up when it is needed.
INSERT INTO snmp_devices (host_id, profile, description, booted_at, looked_at)
SELECT id, 'fortigate', 'Example firewall', now() - interval '84 days 2 hours', now() FROM hosts WHERE name = 'fw-hq-01';
CREATE TEMP TABLE tunnels AS SELECT h.id AS host_id, v.* FROM (VALUES
    ('annex-vpn', 'Down', '10.20.40.2', '10.20.40.0/22', 0, 0, 42),
    ('dc-primary', 'Up', '203.0.113.30', '10.20.60.0/22, 10.20.64.0/24', 310e6, 96e6, 120960),
    ('shop-vpn', 'Up', '203.0.113.44', '10.20.70.0/24', 42e6, 8.1e6, 17280),
    ('dc-backup', 'Down', '203.0.113.31', '10.20.60.0/22', 0, 0, NULL)) v (name, word, gateway, networks, coming, going, minutes) JOIN hosts h ON h.name = 'fw-hq-01';
INSERT INTO device_values (host_id, metric, instance, label, kind, text, at)
SELECT host_id, m.metric, name, name, 'text', m.text, now() FROM tunnels CROSS JOIN LATERAL (VALUES
    ('tunnel_state', word), ('tunnel_gateway', gateway), ('tunnel_local', '198.51.100.2'), ('tunnel_networks', networks)) m (metric, text);
INSERT INTO device_values (host_id, metric, instance, label, kind, unit, value, low, high, at)
SELECT host_id, m.metric, name, name, 'gauge', 'bps', m.value, m.value * 0.3, m.value * 1.4, now() FROM tunnels CROSS JOIN LATERAL (VALUES
    ('tunnel_in', coming), ('tunnel_out', going)) m (metric, value);
INSERT INTO device_offers (host_id, metric, instance, name, recommend, is_new, first_seen)
SELECT host_id, 'tunnel_state', name, 'VPN tunnel ' || name, 'offer', false, now() - interval '20 days' FROM tunnels;
INSERT INTO services (host_id, name, kind, params)
SELECT host_id, 'VPN tunnel ' || name, 'snmp', jsonb_build_object('part', 'health', 'metric', 'tunnel_state', 'instance', name) FROM tunnels WHERE minutes IS NOT NULL;
INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
SELECT host_id, 'VPN tunnel ' || name, CASE word WHEN 'Up' THEN 'OK' ELSE 'CRITICAL' END, 'hard', CASE word WHEN 'Up' THEN 'OK: ' ELSE 'CRITICAL: ' END || name || ': ' || word || '.', now(),
       jsonb_build_object('last_change', extract(epoch FROM now())::bigint - 60 * minutes) FROM tunnels WHERE minutes IS NOT NULL;
INSERT INTO series (host_id, service, metric, instance, kind, unit)
SELECT host_id, '@device', m.metric, name, 'gauge', 'bps' FROM tunnels CROSS JOIN (VALUES ('tunnel_in'), ('tunnel_out')) m (metric);
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes',
       round((CASE s.metric WHEN 'tunnel_in' THEN t.coming ELSE t.going END * (0.65 + 0.35 * cos(n / 30.0) + 0.12 * sin(n / 3.0)))::numeric)
FROM series s JOIN tunnels t ON t.host_id = s.host_id AND t.name = s.instance CROSS JOIN generate_series(0, 287) n
WHERE s.service = '@device' AND s.metric IN ('tunnel_in', 'tunnel_out') AND t.word = 'Up';

-- Subnets of the firewall, with what it has in its ARP table. Two devices use
-- 10.20.50.77, and the name of 10.20.50.90 leads elsewhere.
INSERT INTO interfaces (host_id, key, name, description, if_index, kind, admin_status, oper_status)
SELECT id, v.name, v.name, v.description, v.n, 'virtual', 'up', 'up' FROM (VALUES
    (101, 'lan1.1', 'Network devices'), (110, 'lan1.10', 'Servers'), (112, 'lan1.12', 'Printers'), (150, 'lan1.50', 'Office'),
    (152, 'lan1.52', 'Phones'), (170, 'lan1.70', 'Wi-Fi guests')) v (n, name, description) JOIN hosts h ON h.name = 'fw-hq-01';
INSERT INTO interface_addresses (host_id, address, interface_id, at)
SELECT h.id, v.address::INET, i.id, now() FROM (VALUES
    ('lan1.1', '10.20.0.1/24'), ('lan1.10', '10.20.10.1/24'), ('lan1.12', '10.20.12.1/24'), ('lan1.50', '10.20.50.1/24'),
    ('lan1.52', '10.20.52.1/23'), ('lan1.70', '10.20.70.1/24')) v (port, address)
JOIN hosts h ON h.name = 'fw-hq-01' JOIN interfaces i ON i.host_id = h.id AND i.name = v.port;
INSERT INTO table_reads (host_id, kind, vlan, at) SELECT id, 'arp', 0, now() FROM hosts WHERE name = 'fw-hq-01'
ON CONFLICT (host_id, kind, vlan) DO UPDATE SET at = EXCLUDED.at;
INSERT INTO arp_stays (host_id, interface_id, address, mac, since, until)
SELECT h.id, i.id, v.net::INET + n, ('02:00:5e:' || to_hex(v.k) || ':' || lpad(to_hex(n / 256), 2, '0') || ':' || lpad(to_hex(n % 256), 2, '0'))::MACADDR,
       now() - interval '25 days', CASE WHEN (n * 7919) % 100 < v.quiet THEN now() - (n % 20 + 2) * interval '1 day' END
FROM (VALUES ('lan1.10', '10.20.10.0', 16, 100, 85, 4), ('lan1.12', '10.20.12.0', 17, 30, 75, 10), ('lan1.50', '10.20.50.0', 18, 254, 89, 14),
             ('lan1.52', '10.20.52.0', 19, 300, 70, 9), ('lan1.70', '10.20.70.0', 20, 240, 58, 40)) v (port, net, k, most, share, quiet)
JOIN hosts h ON h.name = 'fw-hq-01' JOIN interfaces i ON i.host_id = h.id AND i.name = v.port
CROSS JOIN generate_series(2, 300) n
WHERE n <= v.most AND (n * 6151) % 100 < v.share AND NOT (v.port = 'lan1.50' AND n IN (77, 90, 112))
  AND NOT EXISTS (SELECT 1 FROM arp_stays s WHERE s.address = v.net::INET + n);
INSERT INTO arp_stays (host_id, interface_id, address, mac, since, until)
SELECT h.id, i.id, v.address::INET, v.mac::MACADDR, now() - v.since::INTERVAL, now() - v.until::INTERVAL FROM (VALUES
    ('10.20.50.77', '02:00:5e:21:00:01', '3 hours', '40 minutes'), ('10.20.50.77', '02:00:5e:21:00:02', '40 minutes', '10 minutes'),
    ('10.20.50.77', '02:00:5e:21:00:01', '10 minutes', NULL), ('10.20.50.90', '02:00:5e:21:00:03', '20 days', '6 days'),
    ('10.20.50.112', '02:00:5e:21:00:03', '6 days', NULL)) v (address, mac, since, until)
JOIN hosts h ON h.name = 'fw-hq-01' JOIN interfaces i ON i.host_id = h.id AND i.name = 'lan1.50';
INSERT INTO station_names (address, dns, points_to, asked_at) VALUES
    ('10.20.50.77', 'pc-till-02.example.org', '{10.20.50.77}', now()), ('10.20.50.90', 'old-pc.example.org', '{10.20.50.112}', now()),
    ('10.20.50.112', 'old-pc.example.org', '{10.20.50.112}', now())
ON CONFLICT (address) DO UPDATE SET dns = EXCLUDED.dns, points_to = EXCLUDED.points_to;
INSERT INTO subnets (network, name, dhcp_first, dhcp_last) VALUES
    ('10.20.50.0/24', '', '10.20.50.60', '10.20.50.249'), ('10.20.52.0/23', '', '10.20.52.10', '10.20.53.200'),
    ('10.20.90.0/24', 'Annex office', NULL, NULL);

-- What the core switch measures itself (IP SLA), and its QoS classes on two
-- ports: the line to the annex is too small for all that wants through.
INSERT INTO snmp_devices (host_id, profile, description, booted_at, looked_at)
SELECT id, 'generic', 'Example switch', now() - interval '41 days 7 hours', now() FROM hosts WHERE name = 'core-sw-01';
CREATE TEMP TABLE sla AS SELECT h.id AS host_id, v.* FROM (VALUES
    ('annex-gateway', 'No answer in time', 'Ping', '10.20.40.1', 60, NULL::float8, NULL::float8, NULL::float8, NULL::float8, 1.9),
    ('annex-voice', 'No answer in time', 'UDP jitter', '10.20.40.1', 60, NULL, NULL, 100, NULL, 3.4),
    ('cloud-calls', 'OK', 'UDP jitter', '203.0.113.60', 60, 24.6, 1.8, 0.4, 4.34, 24),
    ('internet', 'OK', 'Ping', '198.51.100.1', 30, 4.1, NULL, NULL, NULL, 4),
    ('intranet', 'Over its threshold', 'Web page', 'http://intranet.example.org/', 300, 812, NULL, NULL, NULL, 420),
    ('Operation 90', 'Not running', 'DNS lookup', '10.20.0.53', 60, NULL, NULL, NULL, NULL, NULL)) v (name, word, kind, target, every, rtt, jitter, loss, mos, usual) JOIN hosts h ON h.name = 'core-sw-01';
INSERT INTO device_values (host_id, metric, instance, label, kind, text, at)
SELECT host_id, m.metric, name, name, 'text', m.text, now() FROM sla CROSS JOIN LATERAL (VALUES
    ('sla_state', word), ('sla_kind', kind), ('sla_target', target), ('sla_every', every::text)) m (metric, text);
INSERT INTO device_values (host_id, metric, instance, label, kind, unit, value, low, high, at)
SELECT host_id, m.metric, name, name, 'gauge', m.unit, m.value, m.value * 0.8, m.value * 1.3, now() FROM sla CROSS JOIN LATERAL (VALUES
    ('sla_rtt', 'ms', rtt), ('sla_jitter', 'ms', jitter), ('sla_loss_pct', '%', loss), ('sla_mos', '', mos)) m (metric, unit, value) WHERE m.value IS NOT NULL;
CREATE TEMP TABLE qos AS SELECT h.id AS host_id, v.port || ' ' || v.way || ' ' || v.class AS name, v.* FROM (VALUES
    ('0/2', 'out', 'voice', 2.1e6, 0.0), ('0/2', 'out', 'video', 96e6, 0.0), ('0/2', 'out', 'business', 410e6, 0.0), ('0/2', 'out', 'class-default', 640e6, 7.4),
    ('0/2', 'in', 'voice', 1.9e6, 0.0), ('0/2', 'in', 'class-default', 88e6, 0.0),
    ('0/1', 'out', 'shaped / voice', 3.2e6, 0.0), ('0/1', 'out', 'shaped / cloud-apps', 120e6, 0.0), ('0/1', 'out', 'shaped / class-default', 310e6, 0.04)) v (port, way, class, bps, dropped) JOIN hosts h ON h.name = 'core-sw-01';
INSERT INTO device_values (host_id, metric, instance, label, kind, text, at)
SELECT host_id, m.metric, name, name, 'text', m.text, now() FROM qos CROSS JOIN LATERAL (VALUES ('qos_port', port), ('qos_way', way), ('qos_class', class)) m (metric, text);
INSERT INTO device_values (host_id, metric, instance, label, kind, unit, value, low, high, at)
SELECT host_id, m.metric, name, name, 'gauge', m.unit, m.value, 0, m.value * 1.4, now() FROM qos CROSS JOIN LATERAL (VALUES
    ('qos_offered', 'bps', bps), ('qos_dropped_pct', '%', dropped)) m (metric, unit, value);
INSERT INTO device_offers (host_id, metric, instance, name, recommend, is_new, first_seen)
SELECT host_id, 'sla_state', name, 'IP SLA ' || name, 'offer', false, now() - interval '20 days' FROM sla
UNION ALL SELECT host_id, 'qos_dropped_pct', name, 'QoS drops ' || name, 'offer', false, now() - interval '20 days' FROM qos;
INSERT INTO series (host_id, service, metric, instance, kind, unit)
SELECT host_id, '@device', 'sla_rtt', name, 'gauge', 'ms' FROM sla WHERE usual IS NOT NULL
UNION ALL SELECT host_id, '@device', 'qos_offered', name, 'gauge', 'bps' FROM qos;
INSERT INTO metrics (series_id, at, value)
SELECT s.id, now() - n * interval '5 minutes', round((t.usual * (1 + 0.15 * sin(n / 17.0) + 0.2 * random()))::numeric, 2)
FROM series s JOIN sla t ON t.host_id = s.host_id AND t.name = s.instance CROSS JOIN generate_series(0, 287) n
WHERE s.metric = 'sla_rtt' AND NOT (n < 9 AND t.word = 'No answer in time')
UNION ALL
SELECT s.id, now() - n * interval '5 minutes', round((q.bps * (0.65 + 0.35 * cos(n / 40.0) + 0.1 * sin(n / 3.0)))::numeric)
FROM series s JOIN qos q ON q.host_id = s.host_id AND q.name = s.instance CROSS JOIN generate_series(0, 287) n WHERE s.metric = 'qos_offered';
