-- Sentinel 2, migration 0027: Sentinel's own health as a check.
--
-- The host that is Sentinel itself gets check mode 'self', and one service
-- of kind 'self' for each of its parts. The server judges them itself once
-- a minute; nobody can add them to another host. Developer notes:
-- v2/docs/dev/self-monitoring.md.

ALTER TABLE hosts DROP CONSTRAINT hosts_check_mode_check;
ALTER TABLE hosts ADD CONSTRAINT hosts_check_mode_check
    CHECK (check_mode IS NOT NULL AND check_mode IN ('icmp', 'agent', 'tcp', 'none', 'self'));
ALTER TABLE hosts DROP CONSTRAINT hosts_check_target;
ALTER TABLE hosts ADD CONSTRAINT hosts_check_target CHECK (
    check_mode IN ('agent', 'none', 'self')
    OR (check_target = 'address' AND address IS NOT NULL)
    OR (check_target = 'dns_name' AND dns_name IS NOT NULL)
);

ALTER TABLE services DROP CONSTRAINT services_kind_check;
ALTER TABLE services ADD CONSTRAINT services_kind_check
    CHECK (kind IS NOT NULL AND kind IN ('icmp', 'tcp', 'http', 'tls', 'dns', 'domain', 'push', 'self'));

-- Servers that already have the host. One that was given another host
-- check keeps it.
UPDATE hosts SET check_mode = 'self', updated_at = now()
WHERE check_mode = 'none'
  AND to_jsonb(id) = (SELECT value FROM settings WHERE key = 'system.host_id');

INSERT INTO services (host_id, name, kind, params)
SELECT h.id, p.name, 'self', jsonb_build_object('part', p.part)
FROM hosts h
CROSS JOIN (VALUES ('Scheduler', 'scheduler'),
                   ('Result intake', 'intake'),
                   ('Trigger evaluator', 'triggers'),
                   ('Database', 'database')) AS p (name, part)
WHERE to_jsonb(h.id) = (SELECT value FROM settings WHERE key = 'system.host_id')
ON CONFLICT (host_id, lower(name)) DO NOTHING;
