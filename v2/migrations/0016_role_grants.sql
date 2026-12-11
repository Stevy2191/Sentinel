-- Sentinel 2, migration 0016: role grants and more than one role per
-- person (task B9).
--
-- A role is a list of grants: some permissions, everywhere or on some host
-- groups ("Change network devices on Network devices"). A person can have
-- several roles; they may do what any of them allows. Everyone signed in
-- still reads everything in their scope (B6). Developer notes:
-- v2/docs/dev/roles.md.

CREATE TABLE role_grants (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    role_id      BIGINT NOT NULL REFERENCES roles (id) ON DELETE CASCADE,
    position     INT NOT NULL DEFAULT 0,
    -- Permission keys, checked by the server against its registry.
    permissions  TEXT[] NOT NULL CHECK (cardinality(permissions) > 0),
    -- Everywhere, or only on the hosts of the grant's host groups.
    everywhere   BOOLEAN NOT NULL
);
CREATE INDEX role_grants_role ON role_grants (role_id);

-- A host group in use by a grant cannot be deleted, so a grant never
-- silently widens to "nowhere" or shrinks unnoticed.
CREATE TABLE role_grant_groups (
    grant_id       BIGINT NOT NULL REFERENCES role_grants (id) ON DELETE CASCADE,
    host_group_id  BIGINT NOT NULL REFERENCES host_groups (id) ON DELETE RESTRICT,
    PRIMARY KEY (grant_id, host_group_id)
);
CREATE INDEX role_grant_groups_group ON role_grant_groups (host_group_id);

-- What roles had becomes one grant everywhere.
INSERT INTO role_grants (role_id, permissions, everywhere)
SELECT id, permissions, true FROM roles WHERE cardinality(permissions) > 0;
ALTER TABLE roles DROP COLUMN permissions;

-- A person's roles. Every account has at least one; new accounts start
-- as Viewers (the trigger), and the server keeps the list non-empty.
CREATE TABLE user_roles (
    user_id  BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role_id  BIGINT NOT NULL REFERENCES roles (id) ON DELETE RESTRICT,
    PRIMARY KEY (user_id, role_id)
);
CREATE INDEX user_roles_role ON user_roles (role_id);
INSERT INTO user_roles (user_id, role_id) SELECT id, role_id FROM users;
ALTER TABLE users DROP COLUMN role_id;

CREATE FUNCTION users_default_role() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO user_roles (user_id, role_id) VALUES (NEW.id, 3);
    RETURN NEW;
END $$;
CREATE TRIGGER users_default_role AFTER INSERT ON users
    FOR EACH ROW EXECUTE FUNCTION users_default_role();

-- Invitations carry a list of roles.
ALTER TABLE invitations ADD COLUMN role_ids BIGINT[] NOT NULL DEFAULT '{3}'
    CHECK (cardinality(role_ids) > 0);
UPDATE invitations SET role_ids = ARRAY[role_id];
ALTER TABLE invitations DROP COLUMN role_id;
