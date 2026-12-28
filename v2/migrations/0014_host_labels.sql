-- Sentinel 2, migration 0014: host labels (task C3, part 2).
--
-- A label is a free `key:value` pair on a host, one value per key. People
-- set `manual` labels; Sentinel sets `auto` labels from what it detects
-- (`vendor:`, `os:`, `model:`, ...), and people cannot change those.
-- Developer notes: v2/docs/dev/tags.md.

CREATE TABLE host_labels (
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    key         TEXT NOT NULL CHECK (key ~ '^[a-z0-9][a-z0-9_.-]{0,63}$'),
    value       TEXT NOT NULL
                CHECK (length(value) BETWEEN 1 AND 128 AND value = btrim(value) AND value !~ '[[:cntrl:]]'),
    source      TEXT NOT NULL CHECK (source IS NOT NULL AND source IN ('manual', 'auto')),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (host_id, key)
);
CREATE INDEX host_labels_key ON host_labels (key, value);
