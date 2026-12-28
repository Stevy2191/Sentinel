-- Sentinel 2, migration 0140: finding devices on the network by looking at
-- ranges of addresses (phase 4, E1 and E2). Nothing found is monitored until
-- someone says so. Developer notes: v2/docs/dev/discovery.md.

-- What to look for on each address, and what of that to watch.
CREATE TABLE detection_policies (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- Keys of `discovery::policy::LOOKS`.
    look_for   TEXT[] NOT NULL CHECK (cardinality(look_for) BETWEEN 1 AND 30),
    watch      TEXT[] NOT NULL CHECK (watch <@ look_for),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX detection_policies_name ON detection_policies (lower(name));
INSERT INTO detection_policies (name, look_for, watch) VALUES
    ('Office', '{snmp,https,http,ssh,rdp,printing}', '{snmp,https,http,rdp,printing}'),
    ('Servers', '{snmp,https,http,ssh,rdp,smb,dns,smtp}', '{snmp,https,http,ssh,rdp,smb,dns,smtp}'),
    ('Network devices', '{snmp,https,ssh}', '{snmp}');

-- A scan: which addresses, how, and when by itself.
CREATE TABLE scans (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- As typed: a CIDR, an address, or two with a dash.
    ranges         TEXT[] NOT NULL CHECK (cardinality(ranges) BETWEEN 1 AND 256),
    exclusions     TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(exclusions) <= 256),
    -- The only ones that are sent to anything found; SNMPv3 first.
    credential_ids BIGINT[] NOT NULL DEFAULT '{}' CHECK (cardinality(credential_ids) <= 10),
    policy_id      BIGINT NOT NULL REFERENCES detection_policies (id) ON DELETE RESTRICT,
    -- Where devices go that are in no site's networks; NULL is "All hosts".
    folder_id      BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    -- Packets a second to addresses nobody has answered from yet.
    rate           INTEGER NOT NULL DEFAULT 200 CHECK (rate BETWEEN 10 AND 1000),
    -- NULL: only when someone starts it. `hours`: every so many.
    repeat         TEXT CHECK (repeat IN ('daily', 'weekly', 'hours')),
    at_time        TIME,
    -- 1 is Monday.
    weekday        INTEGER CHECK (weekday BETWEEN 1 AND 7),
    every_hours    INTEGER CHECK (every_hours BETWEEN 1 AND 168),
    next_at        TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((repeat IS NOT NULL AND repeat IN ('daily', 'weekly')) = (at_time IS NOT NULL)),
    CHECK ((repeat IS NOT NULL AND repeat = 'weekly') = (weekday IS NOT NULL)),
    CHECK ((repeat IS NOT NULL AND repeat = 'hours') = (every_hours IS NOT NULL))
);
CREATE UNIQUE INDEX scans_name ON scans (lower(name));
CREATE INDEX scans_policy ON scans (policy_id);
CREATE INDEX scans_folder ON scans (folder_id) WHERE folder_id IS NOT NULL;

-- Each time it ran. A server that stops goes on at `position` when it is
-- back, with the plan as it was at the start.
CREATE TABLE scan_runs (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    scan_id    BIGINT NOT NULL REFERENCES scans (id) ON DELETE CASCADE,
    state      TEXT NOT NULL DEFAULT 'waiting'
               CHECK (state IN ('waiting', 'running', 'done', 'stopped', 'failed')),
    plan       JSONB NOT NULL,
    -- Addresses in all, and how many are done.
    total      INTEGER NOT NULL CHECK (total >= 0),
    position   INTEGER NOT NULL DEFAULT 0 CHECK (position BETWEEN 0 AND total),
    -- Of those: something answered; it is a host already; it is new here.
    answered   INTEGER NOT NULL DEFAULT 0,
    known      INTEGER NOT NULL DEFAULT 0,
    found      INTEGER NOT NULL DEFAULT 0,
    -- '' for the schedule.
    asked_by   TEXT NOT NULL DEFAULT '',
    queued_at  TIMESTAMPTZ NOT NULL,
    started_at TIMESTAMPTZ,
    ended_at   TIMESTAMPTZ,
    error      TEXT,
    CHECK ((state IN ('done', 'stopped', 'failed')) = (ended_at IS NOT NULL))
);
-- One at a time of each scan.
CREATE UNIQUE INDEX scan_runs_open ON scan_runs (scan_id) WHERE ended_at IS NULL;
CREATE INDEX scan_runs_scan ON scan_runs (scan_id, id DESC);

-- What was found and is no host. One row for one device, however many
-- addresses it has. All of the text comes from the network.
CREATE TABLE found_devices (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Where it answered, and its other addresses.
    address       INET NOT NULL,
    addresses     INET[] NOT NULL DEFAULT '{}',
    -- From the ARP tables of routers.
    mac           MACADDR,
    -- What tells it from others, when it answers over SNMP.
    serial        TEXT CHECK (length(serial) <= 128),
    chassis       TEXT CHECK (length(chassis) <= 255),
    dns           TEXT CHECK (length(dns) <= 255),
    netbios       TEXT CHECK (length(netbios) <= 15),
    -- vendor, model, os, version, name, location, contact, description, and
    -- `ssh` and `web`: what these two say of themselves.
    facts         JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(facts) = 'object'),
    kind          TEXT NOT NULL DEFAULT 'device' CHECK (kind IN ('device', 'network', 'ups', 'printer')),
    profile       TEXT,
    credential_id BIGINT REFERENCES credentials (id) ON DELETE SET NULL,
    -- Which of the policy's services answer.
    services      TEXT[] NOT NULL DEFAULT '{}',
    -- The checks it gets when it is added: [{"name", "kind", "params"}].
    checks        JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(checks) = 'array'),
    -- What gave it away: ping, ports, snmp, lldp, cdp, arp.
    via           TEXT[] NOT NULL DEFAULT '{}',
    -- Where it would go; NULL is "All hosts".
    folder_id     BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    scan_id       BIGINT REFERENCES scans (id) ON DELETE SET NULL,
    first_seen    TIMESTAMPTZ NOT NULL,
    last_seen     TIMESTAMPTZ NOT NULL,
    -- Someone does not want it. It stays so when it is found again.
    ignored_at    TIMESTAMPTZ,
    ignored_by    TEXT NOT NULL DEFAULT '',
    ignored_why   TEXT NOT NULL DEFAULT '' CHECK (length(ignored_why) <= 500)
);
-- Not unique: after a change of addresses, one that is ignored can have an old one.
CREATE INDEX found_devices_address ON found_devices (address);
CREATE INDEX found_devices_addresses ON found_devices USING GIN (addresses);
CREATE INDEX found_devices_mac ON found_devices (mac) WHERE mac IS NOT NULL;
CREATE INDEX found_devices_serial ON found_devices (serial) WHERE serial IS NOT NULL;
CREATE INDEX found_devices_chassis ON found_devices (chassis) WHERE chassis IS NOT NULL;
CREATE INDEX found_devices_credential ON found_devices (credential_id) WHERE credential_id IS NOT NULL;
CREATE INDEX found_devices_folder ON found_devices (folder_id) WHERE folder_id IS NOT NULL;
CREATE INDEX found_devices_scan ON found_devices (scan_id) WHERE scan_id IS NOT NULL;
