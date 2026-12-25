-- Sentinel 2, migration 0091: which devices are linked (phase 4, B2). One
-- list for the network map and for parents, worked out from what devices hear
-- of each other, what people say and, where nothing else is known, MAC
-- tables. Developer notes: v2/docs/dev/connections.md.

-- When the neighbors of a device were last read to the end.
ALTER TABLE table_reads DROP CONSTRAINT table_reads_kind_check;
ALTER TABLE table_reads ADD CONSTRAINT table_reads_kind_check
    CHECK (kind IS NOT NULL AND kind IN ('mac', 'arp', 'neighbors'));

-- One row per cable. Its id stays when a port of it becomes known later.
CREATE TABLE links (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    a_host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    a_port_id    BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    b_host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    b_port_id    BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    -- How sure it is: both devices say so, one does, a person does, or it
    -- was worked out from what they say about others.
    basis        TEXT NOT NULL CHECK (basis IN ('both_ends', 'one_end', 'person', 'worked_out')),
    -- `lldp`, `cdp`, `person`, `mac_table`.
    sources      TEXT[] NOT NULL CHECK (cardinality(sources) > 0),
    -- A person drew it: it is never removed by itself.
    by_person    BOOLEAN NOT NULL DEFAULT false,
    -- A person does not want to see it.
    hidden       BOOLEAN NOT NULL DEFAULT false,
    first_seen   TIMESTAMPTZ NOT NULL,
    last_seen    TIMESTAMPTZ,
    -- Since when nobody says so any more, though both ends can be asked.
    unseen_since TIMESTAMPTZ,
    -- That is a day ago.
    faded        BOOLEAN NOT NULL DEFAULT false,
    CHECK (a_host_id < b_host_id)
);
CREATE INDEX links_a ON links (a_host_id);
CREATE INDEX links_b ON links (b_host_id);
CREATE INDEX links_a_port ON links (a_port_id) WHERE a_port_id IS NOT NULL;
CREATE INDEX links_b_port ON links (b_port_id) WHERE b_port_id IS NOT NULL;

-- Goes up when a link comes, goes or is another one, and not when it was only
-- seen again: the map is laid out again only then.
CREATE TABLE links_changed (
    one BOOLEAN PRIMARY KEY DEFAULT true CHECK (one),
    n   BIGINT NOT NULL,
    at  TIMESTAMPTZ NOT NULL
);
INSERT INTO links_changed (n, at) VALUES (0, now());

CREATE FUNCTION links_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE links_changed SET n = n + 1, at = now();
    RETURN NULL;
END $$;
CREATE TRIGGER links_come_and_go AFTER INSERT OR DELETE ON links
    FOR EACH ROW EXECUTE FUNCTION links_change();
CREATE TRIGGER links_are_others AFTER UPDATE ON links
    FOR EACH ROW WHEN ((OLD.a_port_id, OLD.b_port_id, OLD.basis, OLD.hidden, OLD.faded)
                       IS DISTINCT FROM (NEW.a_port_id, NEW.b_port_id, NEW.basis, NEW.hidden, NEW.faded))
    EXECUTE FUNCTION links_change();
