-- Sentinel 2, migration 0019: check status and problems (task D3).
--
-- `check_status` is the state engine's memory for each host check
-- (service '') and service: written only by the ingest pipeline, never by
-- configuration changes (#33). `problems` are opened and closed from the
-- engine's events; at most one open problem per (host, service, trigger)
-- (#24), enforced by a partial unique index. Problems are kept (plan:
-- retention table). Developer notes: v2/docs/dev/ingest.md.

CREATE TABLE check_status (
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    service     TEXT NOT NULL CHECK (length(service) <= 200),
    state       TEXT NOT NULL CHECK (state IS NOT NULL AND state IN
                    ('OK', 'WARNING', 'CRITICAL', 'UNKNOWN', 'PENDING', 'UP', 'DOWN', 'UNREACHABLE')),
    state_type  TEXT NOT NULL CHECK (state_type IS NOT NULL AND state_type IN ('soft', 'hard')),
    output      TEXT NOT NULL,
    last_check  TIMESTAMPTZ,
    -- The engine's whole status (sentinel_state::Status) as JSON.
    status      JSONB NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (host_id, service)
);

CREATE TABLE problems (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id         BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- '' for the host check.
    service         TEXT NOT NULL CHECK (length(service) <= 200),
    -- '' for the check's own state; named triggers arrive with D9.
    trigger         TEXT NOT NULL DEFAULT '' CHECK (length(trigger) <= 200),
    severity        TEXT NOT NULL CHECK (severity IS NOT NULL AND severity IN
                        ('information', 'warning', 'average', 'high', 'disaster')),
    output          TEXT NOT NULL,
    opened_at       TIMESTAMPTZ NOT NULL,
    last_change_at  TIMESTAMPTZ NOT NULL,
    -- How often it was raised while open ("Times fired").
    times_fired     INTEGER NOT NULL DEFAULT 1 CHECK (times_fired >= 1),
    -- People were told it opened; its latest state is still held back.
    announced       BOOLEAN NOT NULL DEFAULT false,
    held            BOOLEAN NOT NULL DEFAULT false,
    closed_at       TIMESTAMPTZ,
    close_note      TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX problems_one_open ON problems (host_id, service, trigger) WHERE closed_at IS NULL;
CREATE INDEX problems_host ON problems (host_id, opened_at DESC);
CREATE INDEX problems_open ON problems (opened_at DESC) WHERE closed_at IS NULL;
