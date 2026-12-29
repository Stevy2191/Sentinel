-- Sentinel 2, migration 0240: media servers (later plan, L2). One request
-- round answers all the checks of the kind `media` of a host. "Silo answers"
-- (`part` = `answers`) has the address and the key; the others depend on it.
-- Developer notes: v2/docs/dev/media-servers.md.

-- The new kind joins whatever kinds there are, as in 0202.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''media''))', kinds);
END $$;
CREATE UNIQUE INDEX services_media_answers ON services (host_id)
    WHERE kind = 'media' AND params ->> 'part' = 'answers';

CREATE OR REPLACE VIEW service_links AS
    SELECT service_id, depends_on_id, false AS automatic FROM service_dependencies
    UNION ALL
    SELECT s.id, a.id, true
    FROM services s
    JOIN services a ON a.host_id = s.host_id AND a.kind = s.kind AND a.id <> s.id
         AND a.params ->> 'part' = CASE a.kind WHEN 'agent' THEN 'reports' ELSE 'answers' END
    WHERE s.kind IN ('snmp', 'agent', 'media');

-- What a media server offers to be watched, next to what is read over SNMP
-- and what an agent says.
ALTER TABLE device_offers
    DROP CONSTRAINT device_offers_kind_check,
    ADD CONSTRAINT device_offers_kind_check CHECK (kind IN ('snmp', 'agent', 'media'));
