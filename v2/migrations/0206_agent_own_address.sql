-- Sentinel 2, migration 0206: the address that an agent says its server has
-- (phase 5, C13). Behind address translation all agents come from one.
-- Developer notes: v2/docs/dev/agent.md.

ALTER TABLE agents ADD COLUMN own_address INET;

-- Agents say it when they start. Until then, that of the host.
UPDATE agents a SET own_address = h.address FROM hosts h WHERE h.id = a.host_id AND a.state = 'trusted';
