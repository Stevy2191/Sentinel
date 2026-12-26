-- Ping and traceroute from a switch or a firewall (phase 4, F4), not only
-- from the server.
ALTER TABLE tool_runs DROP CONSTRAINT tool_runs_ran_from_check;
ALTER TABLE tool_runs
    ADD CONSTRAINT tool_runs_ran_from_check CHECK (ran_from IN ('server', 'device')),
    -- The device that asked. Its name stays when the host is deleted.
    ADD COLUMN from_host_id BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    ADD COLUMN from_name    TEXT CHECK (length(from_name) BETWEEN 1 AND 253),
    -- Which of its own addresses it asked from; NULL when it chose.
    ADD COLUMN from_address INET,
    ADD CONSTRAINT tool_runs_from_check CHECK (
        (ran_from = 'device') = (from_name IS NOT NULL)
        AND (ran_from = 'device' OR (from_host_id IS NULL AND from_address IS NULL))
    );
CREATE INDEX tool_runs_from_host ON tool_runs (from_host_id) WHERE from_host_id IS NOT NULL;
