-- Sentinel 2, migration 0036: a deleted host's outages stay (phase 2, B5).
--
-- Problems, their timeline and who was told outlive the host, under its old
-- name and in its folder. A problem's host_id then points at deleted_hosts;
-- host ids are never used twice, so a new host of the same name starts
-- fresh. Developer notes: v2/docs/dev/problems.md.

CREATE TABLE deleted_hosts (
    -- The id it had in hosts.
    id          BIGINT PRIMARY KEY,
    name        TEXT NOT NULL,
    -- Where it was: this decides who may see its problems.
    folder_id   BIGINT NOT NULL REFERENCES folders (id),
    deleted_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX deleted_hosts_folder ON deleted_hosts (folder_id);

-- The host of every problem, there or not. Only for looking back: what is
-- live reads hosts.
CREATE VIEW problem_hosts AS
    SELECT id, name, folder_id, false AS deleted FROM hosts
    UNION ALL
    SELECT id, name, folder_id, true FROM deleted_hosts;

-- Every way to delete a host goes through here.
CREATE FUNCTION keep_deleted_host() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE problems SET closed_at = now(), close_note = 'Host deleted'
    WHERE host_id = OLD.id AND closed_at IS NULL;
    INSERT INTO deleted_hosts (id, name, folder_id)
    SELECT OLD.id, OLD.name, OLD.folder_id
    WHERE EXISTS (SELECT 1 FROM problems WHERE host_id = OLD.id);
    RETURN OLD;
END $$;
CREATE TRIGGER hosts_keep_history BEFORE DELETE ON hosts
    FOR EACH ROW EXECUTE FUNCTION keep_deleted_host();

-- A folder that goes hands its deleted hosts to the one above, whose people
-- could see them all along.
CREATE FUNCTION move_deleted_hosts() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE deleted_hosts SET folder_id = OLD.parent_id WHERE folder_id = OLD.id;
    RETURN OLD;
END $$;
CREATE TRIGGER folders_move_deleted_hosts BEFORE DELETE ON folders
    FOR EACH ROW WHEN (OLD.parent_id IS NOT NULL) EXECUTE FUNCTION move_deleted_hosts();

-- The foreign key would delete the problems with the host. What it did for
-- new ones stays: none for a host that is gone, also when a result arrives
-- while the host is being deleted.
ALTER TABLE problems DROP CONSTRAINT problems_host_id_fkey;
CREATE FUNCTION problem_needs_host() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM 1 FROM hosts WHERE id = NEW.host_id FOR KEY SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'host % does not exist', NEW.host_id
            USING ERRCODE = 'foreign_key_violation';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER problems_need_host BEFORE INSERT ON problems
    FOR EACH ROW EXECUTE FUNCTION problem_needs_host();
