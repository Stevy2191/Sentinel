-- Sentinel 2, migration 0104: a site that somebody put in the middle of a
-- network map. Developer notes: v2/docs/dev/network-map.md.

ALTER TABLE map_changes
    DROP CONSTRAINT map_changes_kind_check,
    DROP CONSTRAINT map_changes_check,
    ADD CONSTRAINT map_changes_kind_check
        CHECK (kind IN ('move', 'name', 'center', 'hide', 'note', 'zone', 'link')),
    ADD CONSTRAINT map_changes_check
        CHECK (CASE kind
                   WHEN 'move' THEN host_id IS NOT NULL AND spot IS NOT NULL
                   WHEN 'name' THEN (host_id IS NULL) <> (site_id IS NULL) AND words <> ''
                   WHEN 'center' THEN site_id IS NOT NULL
                   WHEN 'hide' THEN host_id IS NOT NULL
                   WHEN 'note' THEN spot IS NOT NULL AND words <> ''
                   WHEN 'zone' THEN spot IS NOT NULL AND words <> ''
                   ELSE host_id IS NOT NULL AND other_id IS NOT NULL AND host_id <> other_id
               END);
-- A map has one middle.
CREATE UNIQUE INDEX map_changes_center ON map_changes (folder_id) WHERE kind = 'center';
