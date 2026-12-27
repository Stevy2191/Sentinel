-- Sentinel 2, migration 0203: what an agent offers to be watched (phase 5,
-- D2). A host can be read over SNMP and have an agent too, and each knows only
-- what it offers itself. Developer notes: v2/docs/dev/agent.md.
ALTER TABLE device_offers
    -- The kind of the check that would watch it.
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'snmp' CHECK (kind IN ('snmp', 'agent')),
    DROP CONSTRAINT device_offers_pkey,
    ADD PRIMARY KEY (host_id, kind, metric, instance);
