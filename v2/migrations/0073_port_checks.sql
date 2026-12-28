-- Sentinel 2, migration 0073: ports that are watched (phase 3, D5).
-- Developer notes: v2/docs/dev/devices.md.

ALTER TABLE interfaces
    -- Whether a person wants a check of it; NULL leaves that to its role.
    ADD COLUMN watch           BOOLEAN,
    -- The speed it has when nothing is wrong, and since when it has less.
    ADD COLUMN usual_speed_bps BIGINT CHECK (usual_speed_bps > 0),
    ADD COLUMN slow_since      TIMESTAMPTZ;

ALTER TABLE rules
    -- Only for checks of ports with one of these roles; empty = any check.
    -- Checked in code.
    ADD COLUMN port_roles TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(port_roles) <= 20);
