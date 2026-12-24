-- Sentinel 2, migration 0065: sign-ins for devices (phase 3, B1). Which ones
-- a host tries is the inherited setting `snmp.credentials`; where one may be
-- sent at all is in credential_places, so that a host someone points at
-- their own computer does not get it. Developer notes:
-- v2/docs/dev/credentials.md.

CREATE TABLE credentials (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name             TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- ssh and web are for phase 4.
    kind             TEXT NOT NULL CHECK (kind IN ('snmp_v1', 'snmp_v2c', 'snmp_v3', 'ssh', 'web')),
    -- What may be shown: {"user", "auth", "privacy"}.
    settings         JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    -- {"community"} or {"auth_password", "privacy_password"}, sealed for
    -- `credential:<id>`.
    secrets          BYTEA,
    last_worked_at   TIMESTAMPTZ,
    last_worked_host BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    last_failed_at   TIMESTAMPTZ,
    last_failed_host BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    last_error       TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX credentials_name ON credentials (lower(name));
CREATE INDEX credentials_last_worked_host ON credentials (last_worked_host) WHERE last_worked_host IS NOT NULL;
CREATE INDEX credentials_last_failed_host ON credentials (last_failed_host) WHERE last_failed_host IS NOT NULL;

-- A folder (with everything below it) or a host group each.
CREATE TABLE credential_places (
    credential_id BIGINT NOT NULL REFERENCES credentials (id) ON DELETE CASCADE,
    folder_id     BIGINT REFERENCES folders (id) ON DELETE RESTRICT,
    host_group_id BIGINT REFERENCES host_groups (id) ON DELETE RESTRICT,
    CHECK (num_nonnulls(folder_id, host_group_id) = 1),
    UNIQUE NULLS NOT DISTINCT (credential_id, folder_id, host_group_id)
);
CREATE INDEX credential_places_folder ON credential_places (folder_id) WHERE folder_id IS NOT NULL;
CREATE INDEX credential_places_host_group ON credential_places (host_group_id) WHERE host_group_id IS NOT NULL;
