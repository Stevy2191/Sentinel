-- Sentinel 2, migration 0102: the site at the other end of a circuit
-- (phase 4, B4), for the map of the whole organization. Developer notes:
-- v2/docs/dev/network-map.md.

ALTER TABLE circuits
    -- NULL: the internet, or nobody said.
    ADD COLUMN leads_to BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    ADD CONSTRAINT circuits_leads_elsewhere CHECK (leads_to IS NULL OR leads_to <> folder_id);
CREATE INDEX circuits_leads_to ON circuits (leads_to) WHERE leads_to IS NOT NULL;
