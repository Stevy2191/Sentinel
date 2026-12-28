-- Sentinel 2, migration 0001: the platform tables every later task builds on.
--
-- Rules for every migration (see v2/docs/dev/database.md):
-- * never edit a migration once it is on the v2 branch; add a new one;
-- * all times are TIMESTAMPTZ;
-- * each file runs in one transaction, so TimescaleDB continuous aggregates
--   must be created WITH NO DATA.

-- The metrics store (task D2) needs TimescaleDB. Installing it here makes a
-- plain PostgreSQL server fail on the first start, with a clear message from
-- the store's preflight check, instead of halfway through phase 1.
CREATE EXTENSION IF NOT EXISTS timescaledb;

-- Who did something. Kept as a snapshot (kind, id and name at the time)
-- rather than a foreign key, so history survives when a user is deleted.
CREATE TYPE actor_kind AS ENUM ('system', 'user', 'api_token', 'agent');

-- Key/value settings. Semantics ("env seeds once, the stored value wins")
-- arrive with task A2; this is only the storage.
CREATE TABLE settings (
    key         TEXT PRIMARY KEY
                CHECK (key ~ '^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$'),
    value       JSONB NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_by  TEXT
);

-- One row per change to configuration, with the object before and after.
-- Written by the helper from task A4 on every write path. Kept forever.
CREATE TABLE config_changes (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor_kind   actor_kind NOT NULL,
    actor_id     BIGINT,
    actor_name   TEXT NOT NULL,
    object_type  TEXT NOT NULL CHECK (object_type <> ''),
    object_id    TEXT NOT NULL CHECK (object_id <> ''),
    action       TEXT NOT NULL CHECK (action IN ('create', 'update', 'delete')),
    before       JSONB,
    after        JSONB,
    request_id   TEXT,
    -- create has no "before", delete has no "after", update has both.
    CHECK (
        (action = 'create' AND before IS NULL AND after IS NOT NULL)
        OR (action = 'update' AND before IS NOT NULL AND after IS NOT NULL)
        OR (action = 'delete' AND before IS NOT NULL AND after IS NULL)
    )
);
CREATE INDEX config_changes_object_idx ON config_changes (object_type, object_id, at DESC);
CREATE INDEX config_changes_at_idx ON config_changes (at DESC);

-- Append-only, tamper-evident audit log: sign-ins, secret use, setting
-- changes, device actions. Each row carries the SHA-256 hash of the row
-- before it (prev_hash) and of itself (hash); task A4 writes and verifies
-- the chain. Kept forever.
CREATE TABLE audit_log (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor_kind   actor_kind NOT NULL,
    actor_id     BIGINT,
    actor_name   TEXT NOT NULL,
    action       TEXT NOT NULL CHECK (action <> ''),
    outcome      TEXT NOT NULL CHECK (outcome IN ('success', 'failure', 'denied')),
    target_type  TEXT,
    target_id    TEXT,
    source_ip    INET,
    request_id   TEXT,
    detail       JSONB NOT NULL DEFAULT '{}'::jsonb,
    prev_hash    BYTEA NOT NULL CHECK (octet_length(prev_hash) = 32),
    hash         BYTEA NOT NULL UNIQUE CHECK (octet_length(hash) = 32)
);
CREATE INDEX audit_log_at_idx ON audit_log (at DESC);
CREATE INDEX audit_log_actor_idx ON audit_log (actor_kind, actor_id, at DESC);

-- Append-only at the database level too: rows can be added, never changed
-- or removed, whatever the application does.
CREATE FUNCTION audit_log_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'audit_log is append-only (% refused)', TG_OP
        USING ERRCODE = 'insufficient_privilege';
END;
$$;

CREATE TRIGGER audit_log_no_update_or_delete
    BEFORE UPDATE OR DELETE ON audit_log
    FOR EACH ROW EXECUTE FUNCTION audit_log_append_only();

CREATE TRIGGER audit_log_no_truncate
    BEFORE TRUNCATE ON audit_log
    FOR EACH STATEMENT EXECUTE FUNCTION audit_log_append_only();
