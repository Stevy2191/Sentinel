-- Sentinel 2, migration 0092: parents that Sentinel finds by itself (phase 4,
-- B5). Developer notes: v2/docs/dev/connections.md.

-- Who says so. Sentinel never changes what a person set.
ALTER TABLE host_parents ADD COLUMN source TEXT NOT NULL DEFAULT 'person'
    CHECK (source IN ('person', 'links', 'traceroute'));

-- Where Sentinel itself is plugged in: everything is behind something as seen
-- from there. No row while that is not known.
CREATE TABLE sentinel_place (
    one       BOOLEAN PRIMARY KEY DEFAULT true CHECK (one),
    host_id   BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- A person said so, it is the host with Sentinel's own address, or it is
    -- the switch that has it in its MAC table.
    found_by  TEXT NOT NULL CHECK (found_by IN ('person', 'address', 'mac_table')),
    at        TIMESTAMPTZ NOT NULL
);

-- Parents that are not certain wait for a person here.
CREATE TABLE parent_proposals (
    id        BIGINT GENERATED ALWAYS AS IDENTITY UNIQUE,
    host_id   BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    parent_id BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    source    TEXT NOT NULL CHECK (source IN ('links', 'traceroute')),
    found_at  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (host_id, parent_id),
    CHECK (host_id <> parent_id)
);
CREATE INDEX parent_proposals_parent ON parent_proposals (parent_id);

-- What a person said no to is not proposed again.
CREATE TABLE parents_declined (
    host_id   BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    parent_id BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    PRIMARY KEY (host_id, parent_id)
);
CREATE INDEX parents_declined_parent ON parents_declined (parent_id);

-- When the way to a host without links was traced last.
CREATE TABLE paths_traced (
    host_id BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    at      TIMESTAMPTZ NOT NULL
);
