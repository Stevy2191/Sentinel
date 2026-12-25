-- Sentinel 2, migration 0076: internet lines and other links of a site
-- (phase 3, F1). Developer notes: v2/docs/dev/redundancy.md.

CREATE TABLE circuits (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The site.
    folder_id    BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- Who it is bought from; '' for a line of one's own.
    provider     TEXT NOT NULL DEFAULT '' CHECK (length(provider) <= 100),
    -- What the provider asks for on the phone, and where to call.
    reference    TEXT NOT NULL DEFAULT '' CHECK (length(reference) <= 100),
    phone        TEXT NOT NULL DEFAULT '' CHECK (length(phone) <= 50),
    used_for     TEXT NOT NULL DEFAULT 'primary'
                 CHECK (used_for IS NOT NULL AND used_for IN ('primary', 'backup')),
    -- What was ordered. Without it the speed of the port counts; without
    -- up_bps it is the same both ways.
    down_bps     BIGINT CHECK (down_bps > 0),
    up_bps       BIGINT CHECK (up_bps > 0),
    -- Where it is plugged in, often on a device of this site but not always.
    interface_id BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    notes        TEXT NOT NULL DEFAULT '' CHECK (length(notes) <= 2000),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (up_bps IS NULL OR down_bps IS NOT NULL)
);
CREATE UNIQUE INDEX circuits_name ON circuits (folder_id, lower(name));
CREATE INDEX circuits_interface ON circuits (interface_id) WHERE interface_id IS NOT NULL;
