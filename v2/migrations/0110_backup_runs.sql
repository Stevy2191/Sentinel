-- Sentinel 2, migration 0110: what became of each backup (phase 4, H1).
--
-- The backups themselves are files, and each file says what it is, so the
-- list of backups needs no table and survives a restore. This one also holds
-- those that failed, for the page and the alert. Developer notes:
-- v2/docs/dev/backups.md.

CREATE TABLE backup_runs (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    reason      TEXT NOT NULL CHECK (reason IN ('nightly', 'manual', 'update')),
    contents    TEXT NOT NULL CHECK (contents IN ('full', 'settings')),
    -- Who asked, as they were called then; '' for Sentinel itself.
    asked_by    TEXT NOT NULL DEFAULT '',
    started_at  TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL,
    -- The file, or why there is none.
    file        TEXT,
    bytes       BIGINT,
    error       TEXT CHECK (length(error) <= 2000),
    CHECK ((file IS NULL) = (error IS NOT NULL)),
    CHECK ((file IS NULL) = (bytes IS NULL))
);
CREATE INDEX backup_runs_started ON backup_runs (started_at DESC);
