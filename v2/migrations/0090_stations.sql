-- Sentinel 2, migration 0090: which station is on which port, from the MAC
-- tables of switches, and which address it has, from the ARP tables of routers
-- (phase 4, B1). Developer notes: v2/docs/dev/connections.md.

-- A station on a port: one row for each stay. While `until` is empty it was
-- there when the table of that VLAN was last read (`table_reads`), so a table
-- that says the same as before writes nothing here.
CREATE TABLE mac_stays (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    interface_id BIGINT NOT NULL REFERENCES interfaces (id) ON DELETE CASCADE,
    -- 0: the device does not say.
    vlan         INTEGER NOT NULL CHECK (vlan BETWEEN 0 AND 4094),
    mac          MACADDR NOT NULL,
    since        TIMESTAMPTZ NOT NULL,
    until        TIMESTAMPTZ,
    CHECK (until >= since)
);
-- A switch has a station on one port of a VLAN.
CREATE UNIQUE INDEX mac_stays_now ON mac_stays (host_id, vlan, mac) WHERE until IS NULL;
CREATE INDEX mac_stays_mac ON mac_stays (mac);
CREATE INDEX mac_stays_interface ON mac_stays (interface_id);
CREATE INDEX mac_stays_until ON mac_stays (until) WHERE until IS NOT NULL;

-- The same for the address of a station.
CREATE TABLE arp_stays (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- NULL when it is on none of the ports we know.
    interface_id BIGINT REFERENCES interfaces (id) ON DELETE CASCADE,
    address      INET NOT NULL,
    mac          MACADDR NOT NULL,
    since        TIMESTAMPTZ NOT NULL,
    until        TIMESTAMPTZ,
    CHECK (until >= since)
);
CREATE UNIQUE INDEX arp_stays_now ON arp_stays (host_id, interface_id, address) NULLS NOT DISTINCT
    WHERE until IS NULL;
CREATE INDEX arp_stays_mac ON arp_stays (mac);
CREATE INDEX arp_stays_address ON arp_stays (address);
CREATE INDEX arp_stays_until ON arp_stays (until) WHERE until IS NOT NULL;

-- When a table was last read to its end.
CREATE TABLE table_reads (
    host_id BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    kind    TEXT NOT NULL CHECK (kind IN ('mac', 'arp')),
    -- 0 for ARP, and for a MAC table that does not say.
    vlan    INTEGER NOT NULL CHECK (vlan BETWEEN 0 AND 4094),
    at      TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (host_id, kind, vlan)
);
