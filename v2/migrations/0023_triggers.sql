-- Sentinel 2, migration 0023: triggers (task D9b).
--
-- A trigger is a condition over metrics (a trigger expression, see
-- sentinel_state::expr) on a host, optionally shown under one of its
-- services. When the expression is true a problem opens, keyed by
-- (host, service, trigger name); it closes when the recovery expression
-- (or, without one, the expression) says so. What the evaluator found
-- last is in trigger_state, apart from the configuration (#33).
-- Developer notes: v2/docs/dev/triggers.md.

CREATE TABLE triggers (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- The service it is shown under (by name, like problems); '' = the host.
    service     TEXT NOT NULL DEFAULT '' CHECK (length(service) <= 128),
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 128 AND name = btrim(name)
                       AND name !~ '[[:cntrl:]]'),
    expression  TEXT NOT NULL CHECK (length(expression) BETWEEN 1 AND 2000),
    -- Closes the problem when true; NULL = when the expression is false.
    recovery    TEXT CHECK (recovery IS NULL OR length(recovery) BETWEEN 1 AND 2000),
    severity    TEXT NOT NULL DEFAULT 'average'
                CHECK (severity IS NOT NULL AND severity IN
                       ('information', 'warning', 'average', 'high', 'disaster')),
    enabled     BOOLEAN NOT NULL DEFAULT true,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One name per host, any case (it is the problem key).
CREATE UNIQUE INDEX triggers_host_name ON triggers (host_id, lower(name));

CREATE TABLE trigger_state (
    trigger_id  BIGINT PRIMARY KEY REFERENCES triggers (id) ON DELETE CASCADE,
    -- true, false, or NULL while unknown (no data).
    firing      BOOLEAN NOT NULL DEFAULT false,
    unknown     BOOLEAN NOT NULL DEFAULT false,
    since       TIMESTAMPTZ,
    last_eval   TIMESTAMPTZ NOT NULL,
    output      TEXT NOT NULL DEFAULT '',
    -- Each function call's value at the last evaluation: [{call, value}].
    calls       JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(calls) = 'array')
);
