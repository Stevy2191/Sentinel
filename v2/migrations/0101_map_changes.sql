-- Sentinel 2, migration 0101: what people change on a network map by hand
-- (phase 4, D3). One row per thing that is as somebody wanted it; taking it
-- back deletes the row. Developer notes: v2/docs/dev/network-map.md.

CREATE TABLE map_changes (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The map: the same for every way of looking at it.
    folder_id  BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('move', 'name', 'hide', 'note', 'zone', 'link')),
    -- What was moved, named or hidden, or one end of a link.
    host_id    BIGINT REFERENCES hosts (id) ON DELETE CASCADE,
    -- The other end of a link.
    other_id   BIGINT REFERENCES hosts (id) ON DELETE CASCADE,
    -- A site that has another name on this map.
    site_id    BIGINT REFERENCES folders (id) ON DELETE CASCADE,
    -- A link that is hidden, or the cable that was drawn.
    link_id    BIGINT REFERENCES links (id) ON DELETE CASCADE,
    -- The name, the note, or what a link is.
    words      TEXT NOT NULL DEFAULT '' CHECK (length(words) <= 200),
    -- Where it is: ground, row, column and size.
    spot       JSONB,
    -- The service that gives a link its color.
    service_id BIGINT REFERENCES services (id) ON DELETE SET NULL,
    changed_by TEXT NOT NULL CHECK (length(changed_by) <= 200),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (CASE kind
               WHEN 'move' THEN host_id IS NOT NULL AND spot IS NOT NULL
               WHEN 'name' THEN (host_id IS NULL) <> (site_id IS NULL) AND words <> ''
               WHEN 'hide' THEN host_id IS NOT NULL
               WHEN 'note' THEN spot IS NOT NULL AND words <> ''
               WHEN 'zone' THEN spot IS NOT NULL AND words <> ''
               ELSE host_id IS NOT NULL AND other_id IS NOT NULL AND host_id <> other_id
           END)
);
CREATE INDEX map_changes_folder ON map_changes (folder_id);
CREATE INDEX map_changes_host ON map_changes (host_id) WHERE host_id IS NOT NULL;
CREATE INDEX map_changes_other ON map_changes (other_id) WHERE other_id IS NOT NULL;
CREATE INDEX map_changes_link ON map_changes (link_id) WHERE link_id IS NOT NULL;

-- Goes up when somebody saves. Who began with a lower number gets a warning
-- instead of a mix of both.
CREATE TABLE map_revisions (
    folder_id  BIGINT PRIMARY KEY REFERENCES folders (id) ON DELETE CASCADE,
    n          BIGINT NOT NULL,
    changed_by TEXT NOT NULL CHECK (length(changed_by) <= 200),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
