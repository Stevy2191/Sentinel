-- Sentinel 2, migration 0130: sign-in with Active Directory (phase 4, H4).
--
-- Someone from Active Directory is found by the id the directory gave their
-- account (objectGUID), never by name or email. Groups there give roles and
-- sites. Developer notes: v2/docs/dev/active-directory.md.

ALTER TABLE users
    -- What Windows knows the person by. For `entra` what Microsoft said it
    -- is, which tells that two accounts are one person.
    ADD COLUMN directory_sid     TEXT CHECK (length(directory_sid) BETWEEN 1 AND 184),
    -- For `ad`: tenant id / object id, when they also sign in with Microsoft.
    ADD COLUMN microsoft_id      TEXT CHECK (length(microsoft_id) BETWEEN 1 AND 256),
    -- For `ad`: why they cannot sign in now.
    ADD COLUMN directory_out     TEXT CHECK (directory_out IN ('disabled', 'expired', 'gone', 'no_group')),
    -- For `ad`: when the directory last said that they may.
    ADD COLUMN directory_seen_at TIMESTAMPTZ,
    DROP CONSTRAINT users_external,
    ADD CONSTRAINT users_external CHECK ((source = 'local') = (external_id IS NULL)),
    ADD CONSTRAINT users_directory CHECK (
        (source <> 'local' OR directory_sid IS NULL)
        AND (source <> 'ad' OR directory_sid IS NOT NULL)
        AND (source = 'ad' OR (microsoft_id IS NULL AND directory_out IS NULL AND directory_seen_at IS NULL))
    );
CREATE UNIQUE INDEX users_directory_sid ON users (source, directory_sid) WHERE directory_sid IS NOT NULL;
CREATE UNIQUE INDEX users_microsoft_id ON users (microsoft_id) WHERE microsoft_id IS NOT NULL;

-- A group in Active Directory (or one person there) and what it gives.
CREATE TABLE directory_groups (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- objectGUID. The name follows the directory.
    guid          UUID NOT NULL UNIQUE,
    kind          TEXT NOT NULL CHECK (kind IN ('group', 'person')),
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 256),
    -- The last sync did not find it.
    missing       BOOLEAN NOT NULL DEFAULT false,
    -- Its people are in this user group too, to get alerts with it.
    user_group_id BIGINT REFERENCES user_groups (id) ON DELETE RESTRICT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX directory_groups_user_group ON directory_groups (user_group_id);

CREATE TABLE directory_group_roles (
    group_id BIGINT NOT NULL REFERENCES directory_groups (id) ON DELETE CASCADE,
    role_id  BIGINT NOT NULL REFERENCES roles (id) ON DELETE RESTRICT,
    PRIMARY KEY (group_id, role_id)
);
CREATE INDEX directory_group_roles_role ON directory_group_roles (role_id);

-- Folders and sites its members are limited to; none: everywhere.
CREATE TABLE directory_group_folders (
    group_id  BIGINT NOT NULL REFERENCES directory_groups (id) ON DELETE CASCADE,
    folder_id BIGINT NOT NULL REFERENCES folders (id) ON DELETE RESTRICT,
    PRIMARY KEY (group_id, folder_id)
);
CREATE INDEX directory_group_folders_folder ON directory_group_folders (folder_id);

-- Who was in which group when the directory was last asked.
CREATE TABLE directory_group_members (
    group_id BIGINT NOT NULL REFERENCES directory_groups (id) ON DELETE CASCADE,
    user_id  BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX directory_group_members_user ON directory_group_members (user_id);

-- How the last sync went.
CREATE TABLE directory_sync (
    one        BOOLEAN PRIMARY KEY DEFAULT true CHECK (one),
    -- When one last worked.
    at         TIMESTAMPTZ,
    -- Why the newest one did not, and since when they do not.
    error      TEXT CHECK (length(error) <= 1000),
    failing_at TIMESTAMPTZ,
    CHECK ((error IS NULL) = (failing_at IS NULL))
);
INSERT INTO directory_sync DEFAULT VALUES;

-- Put there by a group in Active Directory, which takes them out again. Who
-- was added by hand stays.
ALTER TABLE user_group_members ADD COLUMN from_directory BOOLEAN NOT NULL DEFAULT false;
