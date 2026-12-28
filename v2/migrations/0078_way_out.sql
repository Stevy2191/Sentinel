-- Sentinel 2, migration 0078: which port the default route goes out of
-- (phase 3, F3). Developer notes: v2/docs/dev/redundancy.md.
ALTER TABLE interfaces ADD COLUMN default_route BOOLEAN NOT NULL DEFAULT false;
