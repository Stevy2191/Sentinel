-- Sentinel 2, migration 0113: how the copies of the backups on a share or in
-- S3 storage are doing. One row; which place it is, the settings say.
-- Developer notes: v2/docs/dev/backups.md.

CREATE TABLE backup_copies (
    one           BOOLEAN PRIMARY KEY DEFAULT true CHECK (one),
    -- In words, without secrets. Another place starts over.
    place         TEXT NOT NULL,
    -- The last time that every backup was there.
    ok_at         TIMESTAMPTZ,
    files         BIGINT NOT NULL DEFAULT 0,
    bytes         BIGINT NOT NULL DEFAULT 0,
    failing_since TIMESTAMPTZ,
    error         TEXT CHECK (length(error) <= 2000),
    CHECK ((failing_since IS NULL) = (error IS NULL))
);
