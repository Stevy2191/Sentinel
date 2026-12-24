-- Sentinel 2, migration 0069: more about ports (phase 3, D1).
-- Developer notes: v2/docs/dev/devices.md.

ALTER TABLE interfaces
    -- A port with a connector, a bundle of ports, or something inside the
    -- device (a VLAN, a tunnel).
    ADD COLUMN kind         TEXT NOT NULL DEFAULT 'virtual'
               CHECK (kind IS NOT NULL AND kind IN ('physical', 'bundle', 'virtual')),
    ADD COLUMN duplex       TEXT CHECK (duplex IN ('half', 'full')),
    -- The VLAN of what comes in without a tag.
    ADD COLUMN vlan         INTEGER CHECK (vlan BETWEEN 1 AND 4094),
    -- Those it carries with a tag, as in `10,20-30`.
    ADD COLUMN tagged_vlans TEXT NOT NULL DEFAULT '' CHECK (length(tagged_vlans) <= 2100);
