-- Sentinel 2, migration 0075: people's own device profiles (phase 3, C6).
-- Those that ship are in the program. Developer notes:
-- v2/docs/dev/device-profiles.md.

CREATE TABLE device_profiles (
    -- As in the file; hosts and checks refer to it.
    id        TEXT PRIMARY KEY CHECK (id ~ '^[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?$'),
    -- The file as it was given, with its comments.
    source    TEXT NOT NULL CHECK (octet_length(source) <= 65536),
    -- No device gets it by itself: it is being tried out.
    hidden    BOOLEAN NOT NULL DEFAULT false,
    -- Who saved it last, as they were called then.
    saved_by  TEXT NOT NULL,
    saved_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
