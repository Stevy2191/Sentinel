-- Sentinel 2, migration 0011: roles and site scopes (task B6).
--
-- A role says what someone can do (a set of permissions); a scope says
-- where (folders or sites; none means everywhere). Every user has one
-- role. Three built-in roles: Administrator (everything, never scoped),
-- Operator and Viewer; admins add their own. Developer notes:
-- v2/docs/dev/roles.md.

CREATE TABLE roles (
    id           BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 4) PRIMARY KEY,
    name         TEXT NOT NULL
                 CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name)
                        AND name !~ '[[:cntrl:]]'),
    description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 500),
    -- 'admin', 'operator' or 'viewer' for the built-in roles, which
    -- cannot be changed or deleted.
    built_in     TEXT UNIQUE CHECK (built_in IS NULL OR built_in IN ('admin', 'operator', 'viewer')),
    -- Permission keys, checked by the server against its registry. The
    -- Administrator role has every permission whatever this holds.
    permissions  TEXT[] NOT NULL DEFAULT '{}',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX roles_name ON roles (lower(name));

INSERT INTO roles (id, name, description, built_in, permissions) OVERRIDING SYSTEM VALUE VALUES
    (1, 'Administrator', 'Everything, including users, roles and settings', 'admin', '{}'),
    (2, 'Operator', 'Acknowledge, comment, downtime, check now and tools; no configuration',
        'operator', '{problems.act,tools.use}'),
    (3, 'Viewer', 'Read only', 'viewer', '{}');

-- New accounts are Viewers until an admin says otherwise.
ALTER TABLE users ADD COLUMN role_id BIGINT NOT NULL DEFAULT 3 REFERENCES roles (id) ON DELETE RESTRICT;
CREATE INDEX users_role ON users (role_id);

-- The account created in first-run setup is the first admin; on a
-- database set up before setup existed, the oldest account is.
UPDATE users SET role_id = 1
WHERE id = coalesce(
    (SELECT admin_user_id FROM first_run WHERE id = 1),
    (SELECT min(id) FROM users)
);

-- Where a user may look and act: these folders (sites are folders) and
-- everything below them. No rows = everywhere. A folder in someone's
-- scope cannot be deleted, so a scope never widens by accident.
CREATE TABLE user_scopes (
    user_id    BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    folder_id  BIGINT NOT NULL REFERENCES folders (id) ON DELETE RESTRICT,
    PRIMARY KEY (user_id, folder_id)
);
CREATE INDEX user_scopes_folder ON user_scopes (folder_id);

-- Invitations carry the role and scope the new account gets.
ALTER TABLE invitations
    ADD COLUMN role_id BIGINT NOT NULL DEFAULT 3 REFERENCES roles (id) ON DELETE RESTRICT,
    ADD COLUMN scope_folder_ids BIGINT[] NOT NULL DEFAULT '{}';
