-- Sentinel 2, migration 0070: restarts of devices (phase 3, E2). The last
-- uptime is kept, so that a restart is noticed after Sentinel itself was
-- off. Developer notes: v2/docs/dev/devices.md.

ALTER TABLE snmp_devices
    -- Its uptime in hundredths of a second when it was seen last, which goes
    -- around after 497 days, and whose it is: the device's or its SNMP
    -- agent's.
    ADD COLUMN uptime       BIGINT CHECK (uptime BETWEEN 0 AND 4294967295),
    ADD COLUMN uptime_of    TEXT CHECK (uptime_of IN ('system', 'agent')),
    ADD COLUMN seen_at      TIMESTAMPTZ,
    -- The last restart that was noticed, and how long it had been up then.
    ADD COLUMN restarted_at TIMESTAMPTZ,
    ADD COLUMN up_before    BIGINT CHECK (up_before >= 0),
    ADD CONSTRAINT snmp_devices_uptime
        CHECK ((uptime IS NULL) = (seen_at IS NULL) AND (uptime IS NULL) = (uptime_of IS NULL));
