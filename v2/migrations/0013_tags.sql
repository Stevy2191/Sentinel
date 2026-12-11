-- Sentinel 2, migration 0013: tag groups and host tags (task C3).
--
-- A tag group is a fixed list of choices (Role, Criticality, ...); a host
-- has at most one choice per group. Tags are set on a host, or on a folder
-- for everything below it, or filled in by Sentinel; "Needs a look" holds
-- guesses Sentinel was unsure of. Site is not stored: it is the host's
-- site folder. Developer notes: v2/docs/dev/tags.md.

CREATE TABLE tag_groups (
    id           BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 100) PRIMARY KEY,
    -- Key of a built-in group; built-ins can be renamed, extended or
    -- hidden but not deleted.
    built_in     TEXT UNIQUE CHECK (built_in IS NULL OR built_in IN
                     ('role', 'criticality', 'environment', 'site', 'category', 'owner_team', 'patch_group')),
    name         TEXT NOT NULL
                 CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    -- What it drives, shown on the Tags and labels page.
    description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 500),
    -- How it is filled in, shown on the Tags and labels page.
    filled_by    TEXT NOT NULL DEFAULT 'You pick' CHECK (length(filled_by) <= 200),
    hidden       BOOLEAN NOT NULL DEFAULT false,
    position     INT NOT NULL DEFAULT 1000,
    -- Built-ins as shipped, for "Reset built-ins to defaults".
    shipped_name        TEXT,
    shipped_description TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX tag_groups_name ON tag_groups (lower(name));

CREATE TABLE tag_choices (
    id           BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 1000) PRIMARY KEY,
    group_id     BIGINT NOT NULL REFERENCES tag_groups (id) ON DELETE CASCADE,
    -- Key of a built-in choice (Sentinel fills tags in by key, so renaming
    -- a built-in choice keeps the automation working).
    built_in     TEXT,
    name         TEXT NOT NULL
                 CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    -- The group's default for hosts with nothing else set.
    is_default   BOOLEAN NOT NULL DEFAULT false,
    position     INT NOT NULL DEFAULT 1000,
    -- Built-in choices as shipped, for "Reset built-ins to defaults".
    shipped_name     TEXT,
    shipped_position INT,
    UNIQUE (group_id, built_in)
);
CREATE UNIQUE INDEX tag_choices_name ON tag_choices (group_id, lower(name));
CREATE UNIQUE INDEX tag_choices_default ON tag_choices (group_id) WHERE is_default;

-- Set by a person on a folder: applies to every host below it unless a
-- closer folder or the host says otherwise.
CREATE TABLE folder_tags (
    folder_id    BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    group_id     BIGINT NOT NULL REFERENCES tag_groups (id) ON DELETE CASCADE,
    choice_id    BIGINT NOT NULL REFERENCES tag_choices (id) ON DELETE CASCADE,
    PRIMARY KEY (folder_id, group_id)
);

-- On a host: `manual` (a person) wins over folders; `auto` (Sentinel)
-- loses to folders.
CREATE TABLE host_tags (
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    group_id     BIGINT NOT NULL REFERENCES tag_groups (id) ON DELETE CASCADE,
    choice_id    BIGINT NOT NULL REFERENCES tag_choices (id) ON DELETE CASCADE,
    source       TEXT NOT NULL CHECK (source IS NOT NULL AND source IN ('manual', 'auto')),
    PRIMARY KEY (host_id, group_id)
);

-- "Needs a look": a guess Sentinel was unsure of, until accepted or
-- dismissed (a dismissed guess is kept so it is not made again).
CREATE TABLE tag_suggestions (
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    group_id     BIGINT NOT NULL REFERENCES tag_groups (id) ON DELETE CASCADE,
    choice_id    BIGINT NOT NULL REFERENCES tag_choices (id) ON DELETE CASCADE,
    reason       TEXT NOT NULL CHECK (length(reason) <= 200),
    dismissed    BOOLEAN NOT NULL DEFAULT false,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (host_id, group_id)
);

INSERT INTO tag_groups (id, built_in, name, description, position, filled_by) OVERRIDING SYSTEM VALUE VALUES
    (1, 'role', 'Role', 'Default checks and thresholds picked at add time; network map tiers', 1, 'Automatic from detection; guesses from the name go to Needs a look'),
    (2, 'criticality', 'Criticality', 'Alert severity, after-hours paging, problem sort order', 2, 'Starts at normal; core, firewall and hypervisor start high'),
    (3, 'environment', 'Environment', 'Test and lab never page; DR map; reports leave out test', 3, 'From the folder or site (set once on the folder)'),
    (4, 'site', 'Site', 'Site-limited roles, site maps, per-site reports and dashboards', 4, 'Automatic from Folders and sites (read only here)'),
    (5, 'category', 'Category', 'Dashboard tiles, Overview totals', 5, 'Automatic from Role'),
    (6, 'owner_team', 'Owner team', 'Who gets the alert, on-call schedule, ticket queue', 6, 'You pick, per folder or per host'),
    (7, 'patch_group', 'Patch group', 'Recurring downtimes silence alerts while patching', 7, 'You pick; servers and hypervisors start in Group A');

INSERT INTO tag_choices (group_id, built_in, name, is_default, position) VALUES
    (1, 'core', 'core', false, 1), (1, 'distribution', 'distribution', false, 2),
    (1, 'access', 'access', false, 3), (1, 'router', 'router', false, 4),
    (1, 'firewall', 'firewall', false, 5), (1, 'wireless_ap', 'wireless AP', false, 6),
    (1, 'server', 'server', false, 7), (1, 'hypervisor', 'hypervisor', false, 8),
    (1, 'storage', 'storage', false, 9), (1, 'ups', 'UPS', false, 10),
    (1, 'printer', 'printer', false, 11), (1, 'camera', 'camera', false, 12),
    (1, 'phone', 'phone', false, 13),
    (2, 'critical', 'critical', false, 1), (2, 'high', 'high', false, 2),
    (2, 'normal', 'normal', true, 3), (2, 'low', 'low', false, 4), (2, 'test', 'test', false, 5),
    (3, 'production', 'production', true, 1), (3, 'dr', 'DR', false, 2),
    (3, 'test', 'test', false, 3), (3, 'lab', 'lab', false, 4),
    (5, 'network', 'Network', false, 1), (5, 'servers', 'Servers', false, 2),
    (5, 'power', 'Power', false, 3), (5, 'wireless', 'Wireless', false, 4),
    (5, 'phones', 'Phones', false, 5), (5, 'cameras', 'Cameras', false, 6),
    (5, 'websites', 'Websites', false, 7),
    (6, 'it', 'IT', false, 1), (6, 'facilities', 'Facilities', false, 2),
    (6, 'public_safety', 'Public safety', false, 3),
    (7, 'group_a', 'Group A (Tue night)', false, 1), (7, 'group_b', 'Group B (Sat)', false, 2),
    (7, 'never', 'Never automatic', false, 3);

UPDATE tag_groups SET shipped_name = name, shipped_description = description;
UPDATE tag_choices SET shipped_name = name, shipped_position = position;
