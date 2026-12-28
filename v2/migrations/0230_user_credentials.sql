-- Sentinel 2, migration 0230: SSH sign-ins that belong to one person. Only
-- that person sees them, and they are used only when that person chooses one.
-- Apart from `credentials`, so that no list, setting or export of the shared
-- ones can reach them. Developer notes: v2/docs/dev/credentials.md.

CREATE TABLE user_credentials (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id        BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- What may be shown: {"user", "sign_in", "enable", "public_key"}.
    settings       JSONB NOT NULL CHECK (jsonb_typeof(settings) = 'object'),
    -- The rest, sealed for `user-credential:<user>:<id>`.
    secrets        BYTEA,
    last_used_at   TIMESTAMPTZ,
    last_used_host BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    -- Why the last use failed; NULL when it worked.
    last_error     TEXT CHECK (length(last_error) <= 500),
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX user_credentials_name ON user_credentials (user_id, lower(name));
CREATE INDEX user_credentials_last_used_host ON user_credentials (last_used_host) WHERE last_used_host IS NOT NULL;

-- The devices that a person said may get their password, by SSH key. Not
-- `ssh_keys`: what others vouched for does not count here.
CREATE TABLE user_devices (
    user_id     BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 100),
    fingerprint TEXT NOT NULL CHECK (length(fingerprint) BETWEEN 1 AND 100),
    met_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, host_id)
);
CREATE INDEX user_devices_host ON user_devices (host_id);

-- The copy that somebody waits for uses this one instead of the shared ones.
ALTER TABLE config_copies
    ADD COLUMN own_credential_id BIGINT REFERENCES user_credentials (id) ON DELETE SET NULL,
    -- A shared one worked before, so its nights are missed when it is gone.
    ADD COLUMN shared_worked BOOLEAN NOT NULL DEFAULT false;
UPDATE config_copies SET shared_worked = true WHERE worked_at IS NOT NULL;
CREATE INDEX config_copies_own_credential ON config_copies (own_credential_id) WHERE own_credential_id IS NOT NULL;

-- The person signed in to the device with their own.
ALTER TABLE tool_runs
    ADD COLUMN own_sign_in BOOLEAN NOT NULL DEFAULT false,
    ADD CONSTRAINT tool_runs_own_check CHECK (NOT own_sign_in OR ran_from = 'device');
