-- Sentinel 2, migration 0015: host groups (task C4).
--
-- A host group is a named set of hosts for rules, downtimes, actions and
-- reports. Its members are the hosts that match its conditions, plus hosts
-- picked by hand. Conditions on the same thing (folders; one tag group; one
-- label key) are alternatives; different things must all match. Developer
-- notes: v2/docs/dev/host-groups.md.

CREATE TABLE host_groups (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name         TEXT NOT NULL
                 CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 500),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX host_groups_name ON host_groups (lower(name));

-- Folders, tag groups and labels a group matches on cannot disappear under
-- it (RESTRICT), so a group never silently grows; the services refuse those
-- deletes with a message first.
CREATE TABLE host_group_conditions (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    group_id      BIGINT NOT NULL REFERENCES host_groups (id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN ('folder', 'tag', 'label')),
    -- kind = folder: the folder, and whether hosts in its subfolders count.
    folder_id     BIGINT REFERENCES folders (id) ON DELETE RESTRICT,
    subfolders    BOOLEAN NOT NULL DEFAULT true,
    -- kind = tag: the tag group and choice (for Site, the site folder id).
    tag_group_id  BIGINT REFERENCES tag_groups (id) ON DELETE RESTRICT,
    choice_id     BIGINT,
    -- kind = label: the key, and the value (any value when NULL).
    label_key     TEXT CHECK (label_key IS NULL OR label_key ~ '^[a-z0-9][a-z0-9_.-]{0,63}$'),
    label_value   TEXT CHECK (label_value IS NULL OR length(label_value) BETWEEN 1 AND 128),
    CHECK (kind <> 'folder' OR folder_id IS NOT NULL),
    CHECK (kind <> 'tag' OR (tag_group_id IS NOT NULL AND choice_id IS NOT NULL)),
    CHECK (kind <> 'label' OR label_key IS NOT NULL)
);
CREATE INDEX host_group_conditions_group ON host_group_conditions (group_id);

-- Hosts picked by hand.
CREATE TABLE host_group_hosts (
    group_id  BIGINT NOT NULL REFERENCES host_groups (id) ON DELETE CASCADE,
    host_id   BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, host_id)
);
