-- Sentinel 2, migration 0008: folders and sites (task C1).
--
-- One tree of folders of any depth under the root, "All hosts" (id 1).
-- A site is a folder flagged as one, with an address, map position and
-- networks; sites are not nested inside sites. Settings set on a folder
-- apply to everything below it unless a nearer folder (or, later, a rule
-- or the host) sets them too. Developer notes: v2/docs/dev/folders.md.

CREATE TABLE folders (
    id          BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 2) PRIMARY KEY,
    parent_id   BIGINT REFERENCES folders (id) ON DELETE RESTRICT,
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 128 AND name = btrim(name)
                       AND name !~ '[/[:cntrl:]]'),
    notes       TEXT NOT NULL DEFAULT '' CHECK (length(notes) <= 20000),
    is_site     BOOLEAN NOT NULL DEFAULT false,
    address     TEXT CHECK (address IS NULL OR length(address) <= 512),
    latitude    DOUBLE PRECISION CHECK (latitude IS NULL OR latitude BETWEEN -90 AND 90),
    longitude   DOUBLE PRECISION CHECK (longitude IS NULL OR longitude BETWEEN -180 AND 180),
    networks    CIDR[] NOT NULL DEFAULT '{}',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Only the root has no parent; the root is never a site.
    CONSTRAINT folders_root CHECK ((parent_id IS NULL) = (id = 1)),
    CONSTRAINT folders_root_not_site CHECK (id <> 1 OR NOT is_site),
    CONSTRAINT folders_position CHECK ((latitude IS NULL) = (longitude IS NULL)),
    -- Site details only on sites.
    CONSTRAINT folders_site_fields CHECK (
        is_site OR (address IS NULL AND latitude IS NULL AND networks = '{}')
    )
);

-- Folder names are unique among siblings, without regard to case.
CREATE UNIQUE INDEX folders_sibling_name ON folders (coalesce(parent_id, 0), lower(name));
CREATE INDEX folders_parent ON folders (parent_id);

INSERT INTO folders (id, parent_id, name) OVERRIDING SYSTEM VALUE VALUES (1, NULL, 'All hosts');

-- Inherited settings set on a folder (keys and values are checked by the
-- server against its registry of inherited settings).
CREATE TABLE folder_settings (
    folder_id   BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    key         TEXT NOT NULL CHECK (key ~ '^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$'),
    value       JSONB NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (folder_id, key)
);
