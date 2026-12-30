-- Sentinel 2, migration 0202: "Agent reports", the check that says when an
-- agent goes silent (phase 5, B6). Developer notes: v2/docs/dev/agent.md.

-- The new kind joins whatever kinds there are, as in 0082.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''agent''))', kinds);
END $$;
CREATE UNIQUE INDEX services_agent_reports ON services (host_id)
    WHERE kind = 'agent' AND params ->> 'part' = 'reports';

-- What an agent finds depends on its reports, as what is read over SNMP
-- depends on "SNMP answers".
CREATE OR REPLACE VIEW service_links AS
    SELECT service_id, depends_on_id, false AS automatic FROM service_dependencies
    UNION ALL
    SELECT s.id, a.id, true
    FROM services s
    JOIN services a ON a.host_id = s.host_id AND a.kind = s.kind AND a.id <> s.id
         AND a.params ->> 'part' = CASE a.kind WHEN 'snmp' THEN 'answers' ELSE 'reports' END
    WHERE s.kind IN ('snmp', 'agent');

ALTER TABLE agents
    -- What it said when it stopped; empty again with its next report.
    ADD COLUMN left_why TEXT CHECK (left_why IN ('stopped', 'shutdown')),
    -- Its own address, when that is also where it spoke from: nothing in
    -- between changed it, so Sentinel may reach the host there.
    ADD COLUMN reach INET;
