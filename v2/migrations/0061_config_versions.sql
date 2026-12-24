-- Earlier versions of the configuration (phase 2, F2): folders, rules, tags,
-- host groups, time periods, alert actions, channels and texts, as one
-- document each. Developer notes: docs/dev/config-versions.md.
CREATE TABLE config_versions (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Who made the changes since the version before (names of then).
    people        TEXT[] NOT NULL DEFAULT '{}',
    -- The newest audit entry about configuration that it includes.
    audit_id      BIGINT NOT NULL,
    -- It was made by going back to that version.
    restored_from BIGINT REFERENCES config_versions (id) ON DELETE SET NULL,
    -- What differs from the version before, for the list.
    changes       JSONB NOT NULL CHECK (jsonb_typeof(changes) = 'array'),
    -- The document, by name, without secrets; and the ids behind the names,
    -- so that something renamed since is still recognized.
    doc           JSONB NOT NULL CHECK (jsonb_typeof(doc) = 'object'),
    ids           JSONB NOT NULL CHECK (jsonb_typeof(ids) = 'object')
);
CREATE INDEX config_versions_at ON config_versions (at);
CREATE INDEX config_versions_restored_from ON config_versions (restored_from);
