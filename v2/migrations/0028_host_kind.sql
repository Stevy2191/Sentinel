-- What a host is (the first question of Add host), so its page shows only
-- what fits: a domain name has no SSH. Later phases add kinds with a new
-- CHECK. Developer notes: v2/docs/dev/hosts.md.
ALTER TABLE hosts ADD COLUMN kind TEXT NOT NULL DEFAULT 'device'
    CONSTRAINT hosts_kind CHECK (kind IS NOT NULL AND kind IN
        ('device', 'website', 'domain', 'certificate', 'port', 'dns', 'job'));

-- Hosts from before: a guess, only where it is plain. Anything with an
-- address, or a port check such as SSH, stays a device. Edit changes it.
UPDATE hosts h SET kind = 'job'
WHERE address IS NULL AND dns_name IS NULL AND check_mode = 'none'
  AND EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id)
  AND NOT EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind <> 'push');

UPDATE hosts h SET kind = CASE
        WHEN EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind = 'http') THEN 'website'
        ELSE 'domain'
    END
WHERE address IS NULL
  -- example.org or www.example.org, not nas-01.example.org.
  AND dns_name ~ '^(www\.)?[^.]+\.[^.]+$'
  AND EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind IN ('http', 'domain'))
  AND NOT EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind IN ('tcp', 'push'));
