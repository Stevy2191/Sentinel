-- Sentinel 2, migration 0103: which way traffic takes to an address that a
-- person chose for a redundancy group (phase 4, B4). Developer notes:
-- v2/docs/dev/redundancy.md.

ALTER TABLE redundancy_groups
    -- An address or a DNS name on the other side; NULL: no way is traced.
    ADD COLUMN route_to    TEXT CHECK (length(route_to) BETWEEN 1 AND 255),
    -- When the way was last traced, and why that failed.
    ADD COLUMN route_at    TIMESTAMPTZ,
    ADD COLUMN route_error TEXT CHECK (length(route_error) <= 500);

-- The way went over it then.
ALTER TABLE redundancy_members ADD COLUMN on_route BOOLEAN NOT NULL DEFAULT false;
