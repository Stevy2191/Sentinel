-- Sentinel 2, migration 0120: MIB files that people added (phase 3, G1).
-- Those that ship are in the program. Developer notes: v2/docs/dev/mibs.md.

CREATE TABLE mib_files (
    -- Never changed: a file that is added again is a new row, which is how
    -- the program knows that what it holds in memory is old.
    id        BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    file_name TEXT NOT NULL CHECK (char_length(file_name) BETWEEN 1 AND 200),
    -- The modules in it. No module is in two files.
    modules   TEXT[] NOT NULL CHECK (cardinality(modules) BETWEEN 1 AND 1000),
    source    TEXT NOT NULL CHECK (octet_length(source) <= 8388608),
    -- Who added it, as they were called then.
    added_by  TEXT NOT NULL,
    added_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
