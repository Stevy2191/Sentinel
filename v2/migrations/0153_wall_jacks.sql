-- Sentinel 2, migration 0153: the wall jack that a switch port is patched to
-- (phase 4, F2). People write this down or import it. Developer notes:
-- v2/docs/dev/wall-jacks.md.
CREATE TABLE wall_jacks (
    interface_id BIGINT PRIMARY KEY REFERENCES interfaces (id) ON DELETE CASCADE,
    room         TEXT NOT NULL DEFAULT '' CHECK (length(room) <= 100),
    jack         TEXT NOT NULL DEFAULT '' CHECK (length(jack) <= 100),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (room <> '' OR jack <> '')
);
