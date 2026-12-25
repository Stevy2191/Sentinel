-- Sentinel 2, migration 0112: its backups are one more part of Sentinel with
-- a check of its own (see 0027). Developer notes: v2/docs/dev/backups.md.

INSERT INTO services (host_id, name, kind, params)
SELECT h.id, 'Backup', 'self', '{"part": "backup"}'
FROM hosts h
WHERE h.check_mode = 'self'
  AND to_jsonb(h.id) = (SELECT value FROM settings WHERE key = 'system.host_id')
ON CONFLICT (host_id, lower(name)) DO NOTHING;

-- Once a week the newest backup is restored beside the database in use, and
-- thrown away again: this is what came of it.
CREATE TABLE backup_trials (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    file        TEXT NOT NULL,
    started_at  TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL,
    -- What was in it, or why it failed.
    hosts       BIGINT,
    error       TEXT CHECK (length(error) <= 2000),
    CHECK ((hosts IS NULL) = (error IS NOT NULL))
);
CREATE INDEX backup_trials_started ON backup_trials (started_at DESC);
