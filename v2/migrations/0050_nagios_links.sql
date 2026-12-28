-- Sentinel 2, migration 0050: what came from Nagios (phase 2, G1).
--
-- Which host or service each name in Nagios became, so that what Nagios
-- says later (nagios.log) can be laid beside what Sentinel says. Developer
-- notes: v2/docs/dev/nagios-import.md.

CREATE TABLE nagios_links (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    nagios_host    TEXT NOT NULL,
    -- NULL: the host itself.
    nagios_service TEXT,
    host_id        BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    service_id     BIGINT REFERENCES services (id) ON DELETE CASCADE,
    imported_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT nagios_links_name UNIQUE NULLS NOT DISTINCT (nagios_host, nagios_service),
    CHECK ((nagios_service IS NULL) = (service_id IS NULL))
);
CREATE INDEX nagios_links_host ON nagios_links (host_id);
CREATE INDEX nagios_links_service ON nagios_links (service_id);
