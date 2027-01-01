-- Sentinel 2, migration 0300: hypervisors (phase 5, section G). One round of
-- requests answers all the checks of the kind `virt`: those of the host that
-- stands for the cluster, of its nodes and of its machines. "Proxmox answers"
-- (`part` = `answers`) has the address and the token.
-- Developer notes: v2/docs/dev/virtualization.md.

-- The new kind joins whatever kinds there are, as in 0202.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''virt''))', kinds);
END $$;
CREATE UNIQUE INDEX services_virt_answers ON services (host_id)
    WHERE kind = 'virt' AND params ->> 'part' = 'answers';
ALTER TABLE device_offers
    DROP CONSTRAINT device_offers_kind_check,
    ADD CONSTRAINT device_offers_kind_check CHECK (kind IN ('snmp', 'agent', 'media', 'virt'));

-- The host that stands for a cluster, or for a node that is in none.
CREATE TABLE virt_clusters (
    host_id  BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    app      TEXT NOT NULL,
    name     TEXT NOT NULL,
    -- One node that is in no cluster.
    single   BOOLEAN NOT NULL,
    version  TEXT,
    quorum   BOOLEAN,
    ceph     TEXT,
    read_at  TIMESTAMPTZ NOT NULL
);

CREATE TABLE virt_nodes (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    cluster_id    BIGINT NOT NULL REFERENCES virt_clusters (host_id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    -- The host that it is.
    host_id       BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    -- Only the name is the same: a person decides.
    same_id       BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    -- Hosts that it is not, as a person said.
    not_same      BIGINT[] NOT NULL DEFAULT '{}',
    online        BOOLEAN NOT NULL,
    address       INET,
    cpu_pct       DOUBLE PRECISION,
    cpus          DOUBLE PRECISION,
    memory_used   DOUBLE PRECISION,
    memory_total  DOUBLE PRECISION,
    disk_used     DOUBLE PRECISION,
    disk_total    DOUBLE PRECISION,
    uptime        DOUBLE PRECISION,
    version       TEXT,
    -- Waiting; NULL when the token may not see them.
    updates       INTEGER,
    -- Certificates that it may show, read over a connection that was trusted.
    certificates  TEXT[] NOT NULL DEFAULT '{}',
    UNIQUE (cluster_id, name)
);
CREATE UNIQUE INDEX virt_nodes_host ON virt_nodes (host_id) WHERE host_id IS NOT NULL;
CREATE INDEX virt_nodes_same ON virt_nodes (same_id) WHERE same_id IS NOT NULL;

CREATE TABLE virt_machines (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    cluster_id    BIGINT NOT NULL REFERENCES virt_clusters (host_id) ON DELETE CASCADE,
    vmid          BIGINT NOT NULL,
    name          TEXT NOT NULL,
    container     BOOLEAN NOT NULL,
    node          TEXT NOT NULL,
    -- On this node since; NULL: since before it was seen first.
    since         TIMESTAMPTZ,
    status        TEXT NOT NULL CHECK (status IN ('running', 'stopped', 'paused', 'unknown')),
    -- When it ran last, as far as Sentinel saw.
    ran_at        TIMESTAMPTZ,
    -- Why it is off: 'person', 'itself', 'backup', or 'before' it was seen
    -- first. NULL while it runs, or while nobody knows yet.
    off_why       TEXT CHECK (off_why IN ('person', 'itself', 'backup', 'before')),
    off_by        TEXT,
    cpu_pct       DOUBLE PRECISION,
    cpus          DOUBLE PRECISION,
    memory_used   DOUBLE PRECISION,
    memory_total  DOUBLE PRECISION,
    disk_used     DOUBLE PRECISION,
    disk_total    DOUBLE PRECISION,
    uptime        DOUBLE PRECISION,
    tags          TEXT[] NOT NULL DEFAULT '{}',
    -- How high availability sees it; NULL when that does not look after it.
    ha            TEXT,
    uuid          UUID,
    macs          MACADDR[] NOT NULL DEFAULT '{}',
    addresses     INET[] NOT NULL DEFAULT '{}',
    backup_at     TIMESTAMPTZ,
    backup_ok     BOOLEAN,
    -- A backup job covers it; NULL when nobody said.
    covered       BOOLEAN,
    host_id       BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    same_id       BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    same_by       TEXT CHECK (same_by IN ('name', 'address')),
    not_same      BIGINT[] NOT NULL DEFAULT '{}',
    -- Nobody wants it in Sentinel.
    ignored_at    TIMESTAMPTZ,
    first_seen    TIMESTAMPTZ NOT NULL,
    -- It was deleted in the hypervisor.
    gone_at       TIMESTAMPTZ,
    UNIQUE (cluster_id, vmid)
);
CREATE UNIQUE INDEX virt_machines_host ON virt_machines (host_id) WHERE host_id IS NOT NULL;
CREATE INDEX virt_machines_same ON virt_machines (same_id) WHERE same_id IS NOT NULL;

-- From one node to another.
CREATE TABLE virt_moves (
    machine_id  BIGINT NOT NULL REFERENCES virt_machines (id) ON DELETE CASCADE,
    at          TIMESTAMPTZ NOT NULL,
    from_node   TEXT NOT NULL,
    to_node     TEXT NOT NULL,
    PRIMARY KEY (machine_id, at)
);

CREATE TABLE virt_storages (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    cluster_id  BIGINT NOT NULL REFERENCES virt_clusters (host_id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    -- '': every node has the same.
    node        TEXT NOT NULL,
    kind        TEXT NOT NULL,
    active      BOOLEAN NOT NULL,
    used        DOUBLE PRECISION,
    total       DOUBLE PRECISION,
    -- What a ZFS pool says of itself.
    health      TEXT,
    UNIQUE (cluster_id, name, node)
);

-- Without the check that has the address there is no cluster.
CREATE FUNCTION virt_cluster_left() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM virt_clusters WHERE host_id = OLD.host_id;
    RETURN NULL;
END $$;
CREATE TRIGGER virt_cluster_left AFTER DELETE ON services FOR EACH ROW
    WHEN (OLD.kind = 'virt' AND OLD.params ->> 'part' = 'answers')
    EXECUTE FUNCTION virt_cluster_left();

-- Whose checks are answered by which cluster. A host can be a machine of one
-- cluster and a node of another.
CREATE VIEW virt_members AS
    SELECT host_id, cluster_id, false AS machine FROM virt_nodes WHERE host_id IS NOT NULL
    UNION ALL
    SELECT host_id, cluster_id, true FROM virt_machines WHERE host_id IS NOT NULL;

CREATE OR REPLACE VIEW service_links AS
    SELECT service_id, depends_on_id, false AS automatic, NULL::BIGINT AS line_id FROM service_dependencies
    UNION ALL
    SELECT s.id, a.id, true, NULL
    FROM services s
    JOIN services a ON a.host_id = s.host_id AND a.kind = s.kind AND a.id <> s.id
         AND a.params ->> 'part' = CASE a.kind WHEN 'agent' THEN 'reports' ELSE 'answers' END
    WHERE s.kind IN ('snmp', 'agent', 'media', 'virt')
    UNION ALL
    -- What is said of a node or a machine needs the cluster to answer.
    SELECT s.id, a.id, true, NULL
    FROM services s
    JOIN virt_members m ON m.host_id = s.host_id AND m.cluster_id <> s.host_id
         AND m.machine = starts_with(s.params ->> 'metric', 'virt_vm_')
    JOIN services a ON a.host_id = m.cluster_id AND a.kind = 'virt' AND a.params ->> 'part' = 'answers'
    WHERE s.kind = 'virt' AND s.params ->> 'part' = 'health'
    UNION ALL
    SELECT service_id, depends_on_id, true, interface_id FROM line_links;

-- The node that a machine runs on is its parent, unless a person set one.
ALTER TABLE host_parents
    DROP CONSTRAINT host_parents_source_check,
    ADD CONSTRAINT host_parents_source_check CHECK (source IN ('person', 'links', 'traceroute', 'hypervisor'));
