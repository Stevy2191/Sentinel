-- Sentinel 2, migration 0025: live updates and saved views (task E2).
--
-- Whoever changes a state or the inventory, the database says so on the
-- channel sentinel_live, with the host's id as the text. The server listens
-- (sentinel-server, live.rs) and tells open browser tabs. PostgreSQL sends
-- equal notifications of one transaction only once.

CREATE FUNCTION sentinel_live_host() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_NAME = 'hosts' THEN
        PERFORM pg_notify('sentinel_live', coalesce(NEW.id, OLD.id)::text);
    ELSE
        PERFORM pg_notify('sentinel_live', coalesce(NEW.host_id, OLD.host_id)::text);
    END IF;
    RETURN NULL;
END $$;

-- A check writes its row on every result; only a new state is news.
CREATE TRIGGER check_status_live_change AFTER UPDATE ON check_status
    FOR EACH ROW WHEN (OLD.state IS DISTINCT FROM NEW.state
                       OR OLD.state_type IS DISTINCT FROM NEW.state_type
                       OR OLD.service IS DISTINCT FROM NEW.service)
    EXECUTE FUNCTION sentinel_live_host();
CREATE TRIGGER check_status_live_rows AFTER INSERT OR DELETE ON check_status
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();
CREATE TRIGGER hosts_live AFTER INSERT OR UPDATE OR DELETE ON hosts
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();
CREATE TRIGGER services_live AFTER INSERT OR UPDATE OR DELETE ON services
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();

-- A list page's filters, sorting and columns under a name, per person.
CREATE TABLE saved_views (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id     BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The list it belongs to, e.g. 'hosts'.
    page        TEXT NOT NULL CHECK (page ~ '^[a-z][a-z-]{0,31}$'),
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    -- The page's address after the '?', as the web UI writes it.
    query       TEXT NOT NULL CHECK (length(query) <= 2000),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX saved_views_name ON saved_views (user_id, page, lower(name));
