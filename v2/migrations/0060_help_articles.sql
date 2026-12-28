-- Sentinel 2, migration 0060: your own Help articles (phase 2, F4).
--
-- Runbooks an administrator writes, with their pictures. They are in the
-- database so that a backup has them. Developer notes: v2/docs/dev/help.md.

CREATE TABLE help_articles (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Its address (/help/our-...) and what settings refer to. The prefix
    -- keeps it apart from the articles that come with Sentinel.
    slug        TEXT NOT NULL UNIQUE CHECK (slug ~ '^our-[a-z0-9]+(-[a-z0-9]+)*$' AND length(slug) <= 80),
    title       TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120 AND title = btrim(title)),
    -- Markdown.
    body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 100000),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_by  TEXT NOT NULL
);
CREATE UNIQUE INDEX help_articles_title ON help_articles (lower(title));

CREATE TABLE help_images (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
    data        BYTEA NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 5242880),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The runbook for one service; hosts take theirs from the inherited setting
-- help.runbook.
ALTER TABLE services
    ADD COLUMN runbook TEXT REFERENCES help_articles (slug) ON UPDATE CASCADE ON DELETE RESTRICT;
CREATE INDEX services_runbook ON services (runbook) WHERE runbook IS NOT NULL;
