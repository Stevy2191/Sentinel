-- Sentinel 2, migration 0155: the way to an outside service, over time
-- (phase 4, F10). Developer notes: v2/docs/dev/outside-services.md.

ALTER TABLE outside_services
    -- Follow the way to it.
    ADD COLUMN follow BOOLEAN NOT NULL DEFAULT true,
    -- Why the last try found nothing; '' when it did.
    ADD COLUMN route_error TEXT NOT NULL DEFAULT '' CHECK (length(route_error) <= 500),
    ADD COLUMN route_tried_at TIMESTAMPTZ;

-- Ten rounds of packets each, every ten minutes; kept for 30 days.
CREATE TABLE outside_routes (
    id      BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    at      TIMESTAMPTZ NOT NULL,
    address INET NOT NULL,
    reached BOOLEAN NOT NULL,
    -- [{number, addresses, name, lost, best, typical, worst}]
    steps   JSONB NOT NULL
);
CREATE INDEX outside_routes_host ON outside_routes (host_id, at DESC);
CREATE INDEX outside_routes_at ON outside_routes (at);
