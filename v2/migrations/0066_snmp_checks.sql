-- Sentinel 2, migration 0066: checks that are read over SNMP (phase 3, B3).
-- One poll of a device answers all of them. The one that says whether SNMP
-- answers has {"part": "answers"}; the others depend on it by themselves.
-- Developer notes: v2/docs/dev/devices.md.

-- 'date' belongs to migration 0082, which may be there already.
ALTER TABLE services DROP CONSTRAINT services_kind_check;
ALTER TABLE services ADD CONSTRAINT services_kind_check
    CHECK (kind IS NOT NULL AND kind IN
        ('icmp', 'tcp', 'http', 'tls', 'dns', 'domain', 'push', 'self', 'date', 'snmp'));
CREATE UNIQUE INDEX services_snmp_answers ON services (host_id)
    WHERE kind = 'snmp' AND params ->> 'part' = 'answers';

-- What is known of a device from reading it: the credential it accepted, so
-- that the next poll starts with that one.
CREATE TABLE snmp_devices (
    host_id       BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    credential_id BIGINT REFERENCES credentials (id) ON DELETE SET NULL,
    answered_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX snmp_devices_credential ON snmp_devices (credential_id) WHERE credential_id IS NOT NULL;

-- Every dependency: those people set, and those that go without saying.
CREATE VIEW service_links AS
    SELECT service_id, depends_on_id, false AS automatic FROM service_dependencies
    UNION ALL
    SELECT s.id, a.id, true
    FROM services s
    JOIN services a ON a.host_id = s.host_id AND a.kind = 'snmp' AND a.params ->> 'part' = 'answers'
    WHERE s.kind = 'snmp' AND s.id <> a.id;

CREATE OR REPLACE VIEW service_dependency_states AS
    SELECT s.host_id, s.name AS service, a.host_id AS on_host_id, a.name AS on_service, cs.state, cs.last_check
    FROM service_links d
    JOIN services s ON s.id = d.service_id
    JOIN services a ON a.id = d.depends_on_id AND a.state = 'enabled'
    JOIN hosts h ON h.id = a.host_id AND h.state = 'enabled'
    JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.name AND cs.state <> 'PENDING';
