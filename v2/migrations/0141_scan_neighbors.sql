-- Sentinel 2, migration 0141: a scan that goes from neighbor to neighbor
-- instead of over every address of its ranges (phase 4, E3).
-- Developer notes: v2/docs/dev/discovery.md.

ALTER TABLE scans
    -- `every`: each address of the ranges. `neighbors`: those that devices
    -- know over LLDP, CDP and ARP, as far as they are in the ranges.
    ADD COLUMN method TEXT NOT NULL DEFAULT 'every' CHECK (method IN ('every', 'neighbors'));
