-- Sentinel 2, migration 0207: which program an agent runs, and why its last
-- update did not work (phase 5, C4). Agents say both when they start.
-- Developer notes: v2/docs/dev/agent.md.

ALTER TABLE agents
    -- SHA-256, in hexadecimal. NULL: an agent that cannot update itself yet.
    ADD COLUMN program TEXT CHECK (program ~ '^[0-9a-f]{64}$'),
    ADD COLUMN update_failed TEXT NOT NULL DEFAULT '';
