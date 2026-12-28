-- Sentinel 2, migration 0142: rules that add found devices by themselves
-- (phase 4, E5). Developer notes: v2/docs/dev/discovery.md.

CREATE TABLE auto_add_rules (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    enabled      BOOLEAN NOT NULL DEFAULT true,
    -- What a device must match. An empty one does not matter, but one at
    -- least is set: no rule adds everything.
    ranges       TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(ranges) <= 256),
    maker        TEXT NOT NULL DEFAULT '' CHECK (length(maker) <= 100),
    -- `*` stands for anything.
    name_like    TEXT NOT NULL DEFAULT '' CHECK (length(name_like) <= 100),
    -- NULL: where the inbox proposes it.
    folder_id    BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    -- Hosts in 24 hours. The others wait in the inbox.
    daily_limit  INTEGER NOT NULL DEFAULT 20 CHECK (daily_limit BETWEEN 1 AND 500),
    -- Who gets an email about what it added.
    tell_user_id BIGINT REFERENCES users (id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (cardinality(ranges) > 0 OR maker <> '' OR name_like <> '')
);
CREATE UNIQUE INDEX auto_add_rules_name ON auto_add_rules (lower(name));
CREATE INDEX auto_add_rules_folder ON auto_add_rules (folder_id) WHERE folder_id IS NOT NULL;
CREATE INDEX auto_add_rules_tell ON auto_add_rules (tell_user_id) WHERE tell_user_id IS NOT NULL;

-- What they added. Kept a year: a host that someone deletes is not added
-- again by a rule as long as this says that one was.
CREATE TABLE auto_added (
    id        BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    rule_id   BIGINT REFERENCES auto_add_rules (id) ON DELETE SET NULL,
    rule_name TEXT NOT NULL,
    -- NULL: someone deleted it.
    host_id   BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    host_name TEXT NOT NULL,
    address   INET NOT NULL,
    added_at  TIMESTAMPTZ NOT NULL
);
CREATE INDEX auto_added_at ON auto_added (added_at DESC);
CREATE INDEX auto_added_rule ON auto_added (rule_id, added_at) WHERE rule_id IS NOT NULL;
CREATE INDEX auto_added_host ON auto_added (host_id) WHERE host_id IS NOT NULL;

-- Why a rule that matches did not add it.
ALTER TABLE found_devices ADD COLUMN not_added TEXT CHECK (length(not_added) <= 500);
