-- Network tools (phase 4, F3): what people ran, against what, and what came of
-- it. Purged after 90 days (tool_runs::purge).
CREATE TABLE tool_runs (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tool        TEXT NOT NULL CHECK (tool IN ('ping', 'mtr', 'traceroute', 'dns', 'ports', 'certificate')),
    -- `interrupted`: Sentinel stopped while it ran.
    status      TEXT NOT NULL DEFAULT 'running'
                CHECK (status IN ('running', 'done', 'stopped', 'failed', 'interrupted')),
    user_id     BIGINT REFERENCES users (id) ON DELETE SET NULL,
    user_name   TEXT NOT NULL,
    -- Where it ran. Agents and switches come later.
    ran_from    TEXT NOT NULL DEFAULT 'server' CHECK (ran_from IN ('server')),
    -- As it was typed, the address that was asked, and the host if it is one.
    target      TEXT NOT NULL CHECK (length(target) BETWEEN 1 AND 253),
    address     INET,
    host_id     BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    options     JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(options) = 'object'),
    -- `sentinel_server::tools::Found`; empty while it runs.
    found       JSONB,
    summary     TEXT NOT NULL DEFAULT '',
    error       TEXT,
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    CHECK ((status = 'running') = (finished_at IS NULL))
);
CREATE INDEX tool_runs_started ON tool_runs (started_at);
CREATE INDEX tool_runs_user ON tool_runs (user_id, id);
CREATE INDEX tool_runs_host ON tool_runs (host_id) WHERE host_id IS NOT NULL;
