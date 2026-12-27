-- Sentinel 2, migration 0205: an agent that waits may be a host by its address,
-- or by name and address (phase 5, C8). Developer notes: v2/docs/dev/agent.md.

ALTER TABLE agents DROP CONSTRAINT agents_match_by_check;
ALTER TABLE agents ADD CONSTRAINT agents_match_by_check
    CHECK (match_by IN ('token', 'uuid', 'mac', 'name_address', 'name', 'address'));
