-- Sentinel 2, migration 0040: Sign in with Microsoft (phase 2, F1).
--
-- Accounts from Microsoft Entra ID are found by who they are there, never
-- by name or email, since those can change hands. Entra groups give roles
-- and sites. Developer notes: v2/docs/dev/microsoft-sign-in.md.

-- For `entra`: tenant id / object id. A local account has none.
ALTER TABLE users
    ADD COLUMN external_id TEXT CHECK (length(external_id) BETWEEN 1 AND 256),
    ADD CONSTRAINT users_external CHECK (CASE source WHEN 'local' THEN external_id IS NULL
                                                     WHEN 'entra' THEN external_id IS NOT NULL
                                                     ELSE true END);
CREATE UNIQUE INDEX users_external_id ON users (source, external_id) WHERE external_id IS NOT NULL;

-- A group in Entra (or one person there) and what its members get.
CREATE TABLE microsoft_groups (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The object id in Entra.
    object_id  TEXT NOT NULL UNIQUE
               CHECK (object_id ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'),
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 128),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE microsoft_group_roles (
    group_id BIGINT NOT NULL REFERENCES microsoft_groups (id) ON DELETE CASCADE,
    role_id  BIGINT NOT NULL REFERENCES roles (id) ON DELETE RESTRICT,
    PRIMARY KEY (group_id, role_id)
);
CREATE INDEX microsoft_group_roles_role ON microsoft_group_roles (role_id);

-- Folders and sites its members are limited to; none: everywhere.
CREATE TABLE microsoft_group_folders (
    group_id  BIGINT NOT NULL REFERENCES microsoft_groups (id) ON DELETE CASCADE,
    folder_id BIGINT NOT NULL REFERENCES folders (id) ON DELETE RESTRICT,
    PRIMARY KEY (group_id, folder_id)
);
CREATE INDEX microsoft_group_folders_folder ON microsoft_group_folders (folder_id);

-- Who was in which group at their last sign-in, so that a change to a
-- group reaches its members at once.
CREATE TABLE microsoft_group_members (
    group_id BIGINT NOT NULL REFERENCES microsoft_groups (id) ON DELETE CASCADE,
    user_id  BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX microsoft_group_members_user ON microsoft_group_members (user_id);
