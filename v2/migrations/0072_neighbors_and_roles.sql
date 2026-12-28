-- Sentinel 2, migration 0072: what is on the other end of a port, and what
-- a port is for (phase 3, D3 and D4). Phase 4's map draws from this.
-- Developer notes: v2/docs/dev/devices.md.

ALTER TABLE interfaces
    -- The bundle this port is part of. It stays while the port is down.
    ADD COLUMN bundle_id   BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    -- NULL while the port is up.
    ADD COLUMN down_since  TIMESTAMPTZ,
    ADD COLUMN role        TEXT NOT NULL DEFAULT 'access'
               CHECK (role IS NOT NULL AND role IN
                  ('uplink', 'network_link', 'wan', 'server', 'access_point', 'phone', 'access', 'unused')),
    -- Why it has that role, in words; '' when nothing says otherwise.
    ADD COLUMN role_reason TEXT NOT NULL DEFAULT '' CHECK (length(role_reason) <= 500),
    -- A person chose it: it never changes by itself.
    ADD COLUMN role_set    BOOLEAN NOT NULL DEFAULT false,
    ADD CHECK (bundle_id <> id);
CREATE INDEX interfaces_bundle ON interfaces (bundle_id) WHERE bundle_id IS NOT NULL;
CREATE INDEX interfaces_mac ON interfaces (mac) WHERE mac IS NOT NULL;
UPDATE interfaces SET down_since = now() WHERE oper_status NOT IN ('up', 'unknown');

ALTER TABLE snmp_devices
    -- What it calls itself to its neighbors: sysName, and its LLDP chassis id.
    ADD COLUMN sys_name TEXT CHECK (length(sys_name) <= 255),
    ADD COLUMN chassis  TEXT CHECK (length(chassis) <= 255);
CREATE INDEX snmp_devices_chassis ON snmp_devices (chassis) WHERE chassis IS NOT NULL;

-- What a device hears on its ports, over LLDP or CDP. One device that speaks
-- both has two rows.
CREATE TABLE neighbors (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- NULL when the device does not say on which port.
    interface_id BIGINT REFERENCES interfaces (id) ON DELETE CASCADE,
    protocol     TEXT NOT NULL CHECK (protocol IS NOT NULL AND protocol IN ('lldp', 'cdp')),
    -- What it is recognized by: its LLDP chassis id, or its CDP device id.
    key          TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 300),
    name         TEXT NOT NULL DEFAULT '' CHECK (length(name) <= 255),
    -- Its port as it says it, and what people wrote on that port.
    port         TEXT NOT NULL DEFAULT '' CHECK (length(port) <= 255),
    port_label   TEXT NOT NULL DEFAULT '' CHECK (length(port_label) <= 255),
    description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 255),
    address      INET,
    kind         TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN
                    ('switch', 'router', 'access_point', 'phone', 'server', 'other')),
    -- Which of our hosts it is, and which port of it.
    peer_id      BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    peer_port_id BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    first_seen   TIMESTAMPTZ NOT NULL,
    last_seen    TIMESTAMPTZ NOT NULL,
    -- The port is up and it is not there any more. A port that is down says
    -- nothing of what is behind it.
    gone_at      TIMESTAMPTZ,
    UNIQUE NULLS NOT DISTINCT (host_id, interface_id, protocol, key)
);
CREATE INDEX neighbors_interface ON neighbors (interface_id);
CREATE INDEX neighbors_peer ON neighbors (peer_id) WHERE peer_id IS NOT NULL;
CREATE INDEX neighbors_peer_port ON neighbors (peer_port_id) WHERE peer_port_id IS NOT NULL;
CREATE INDEX neighbors_last_seen ON neighbors (last_seen);
