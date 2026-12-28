-- Sentinel 2, migration 0017: rules, "Thresholds and settings" (task C5).
--
-- A rule gives settings to the hosts it matches. Rules live in rule sets
-- (one per topic, defined in code: crate::rules::RULE_SETS) and are tried
-- in position order; for each setting the first matching rule that sets it
-- wins. Conditions on the same thing are alternatives, different things
-- must all match (as for host groups); a rule with no conditions matches
-- every host. Developer notes: v2/docs/dev/rules.md.

CREATE TABLE rules (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    rule_set    TEXT NOT NULL CHECK (rule_set ~ '^[a-z][a-z0-9_.]{0,63}$'),
    position    INT NOT NULL CHECK (position >= 0),
    -- A regular expression on the host name (any case); none = any name.
    host_name   TEXT CHECK (host_name IS NULL OR length(host_name) BETWEEN 1 AND 200),
    -- Setting key to value; keys belong to the rule set (checked in code).
    settings    JSONB NOT NULL CHECK (jsonb_typeof(settings) = 'object' AND settings <> '{}'::jsonb),
    enabled     BOOLEAN NOT NULL DEFAULT true,
    -- After this the rule no longer applies (kept, shown as expired).
    expires_at  TIMESTAMPTZ,
    note        TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 500),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX rules_set ON rules (rule_set, position);

-- Folders, tag groups and host groups a rule matches on cannot disappear
-- under it (RESTRICT); the services refuse those deletes with a message
-- first.
CREATE TABLE rule_conditions (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    rule_id        BIGINT NOT NULL REFERENCES rules (id) ON DELETE CASCADE,
    kind           TEXT NOT NULL
                   CHECK (kind IS NOT NULL AND kind IN ('folder', 'tag', 'label', 'host_group')),
    folder_id      BIGINT REFERENCES folders (id) ON DELETE RESTRICT,
    subfolders     BOOLEAN NOT NULL DEFAULT true,
    tag_group_id   BIGINT REFERENCES tag_groups (id) ON DELETE RESTRICT,
    choice_id      BIGINT,
    label_key      TEXT CHECK (label_key IS NULL OR label_key ~ '^[a-z0-9][a-z0-9_.-]{0,63}$'),
    label_value    TEXT CHECK (label_value IS NULL OR length(label_value) BETWEEN 1 AND 128),
    host_group_id  BIGINT REFERENCES host_groups (id) ON DELETE RESTRICT,
    CHECK (kind <> 'folder' OR folder_id IS NOT NULL),
    CHECK (kind <> 'tag' OR (tag_group_id IS NOT NULL AND choice_id IS NOT NULL)),
    CHECK (kind <> 'label' OR label_key IS NOT NULL),
    CHECK (kind <> 'host_group' OR host_group_id IS NOT NULL)
);
CREATE INDEX rule_conditions_rule ON rule_conditions (rule_id);
