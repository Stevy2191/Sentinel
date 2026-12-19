-- Sentinel 2, migration 0020: services (task D4).
--
-- A service is one check on a host (HTTP on the web server, a TCP port, a
-- DNS lookup). The host's own up/down check comes from hosts.check_mode
-- and is not a row here. Results, state and problems are keyed by the
-- service name (check_status, problems). Developer notes:
-- v2/docs/dev/scheduler.md.

CREATE TABLE services (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 128 AND name = btrim(name)
                       AND name !~ '[[:cntrl:]]'),
    -- Which probe runs it. push = the check reports in (D8), never polled.
    kind        TEXT NOT NULL
                CHECK (kind IS NOT NULL AND kind IN ('icmp', 'tcp', 'http', 'tls', 'dns', 'domain', 'push')),
    -- Probe settings (port, URL, expected values...), checked by the server.
    params      JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(params) = 'object'),
    state       TEXT NOT NULL DEFAULT 'enabled'
                CHECK (state IS NOT NULL AND state IN ('enabled', 'disabled', 'paused')),
    state_note  TEXT NOT NULL DEFAULT '' CHECK (length(state_note) <= 500),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One name per host, any case.
CREATE UNIQUE INDEX services_host_name ON services (host_id, lower(name));
