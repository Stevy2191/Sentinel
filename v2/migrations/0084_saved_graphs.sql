-- Sentinel 2, migration 0084: graphs people put together (phase 3, H8).
--
-- A graph is a list of values (series ids) and how to draw them. It is its
-- owner's; a shared one is there for everyone and stays when its owner is
-- deleted. Developer notes: v2/docs/dev/graphs.md.

CREATE TABLE saved_graphs (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    owner_id    BIGINT REFERENCES users (id) ON DELETE SET NULL,
    -- As they were called when they saved it.
    owner       TEXT NOT NULL,
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 100 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    shared      BOOLEAN NOT NULL DEFAULT false,
    -- {"series": [1, 2], "hours": 168, "fit": false, "stack": false, ...}
    content     JSONB NOT NULL CHECK (jsonb_typeof(content) = 'object'),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX saved_graphs_name ON saved_graphs (owner_id, lower(name));

-- Nobody could see or delete a private graph without an owner.
CREATE FUNCTION drop_private_graphs() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM saved_graphs WHERE owner_id = OLD.id AND NOT shared;
    RETURN OLD;
END $$;
CREATE TRIGGER users_private_graphs BEFORE DELETE ON users
    FOR EACH ROW EXECUTE FUNCTION drop_private_graphs();
