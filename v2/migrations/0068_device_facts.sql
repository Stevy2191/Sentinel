-- Sentinel 2, migration 0068: what a device is (phase 3, C2). Vendor, model,
-- version and serial number are in `host_inventory` (item `device`), with
-- their history. Developer notes: v2/docs/dev/devices.md.

ALTER TABLE snmp_devices
    -- The profile it was given; one of people's own can be gone.
    ADD COLUMN profile     TEXT CHECK (length(profile) BETWEEN 1 AND 64),
    -- sysObjectID and sysDescr, which the profile was picked by.
    ADD COLUMN object_id   TEXT CHECK (length(object_id) <= 1000),
    ADD COLUMN description TEXT CHECK (length(description) <= 1000),
    -- When it started, from its uptime.
    ADD COLUMN booted_at   TIMESTAMPTZ,
    -- When all this was read.
    ADD COLUMN looked_at   TIMESTAMPTZ;

ALTER TABLE hosts DROP CONSTRAINT hosts_kind;
ALTER TABLE hosts ADD CONSTRAINT hosts_kind CHECK (kind IS NOT NULL AND kind IN
    ('device', 'network', 'ups', 'printer', 'website', 'domain', 'certificate', 'port', 'dns', 'job'));
