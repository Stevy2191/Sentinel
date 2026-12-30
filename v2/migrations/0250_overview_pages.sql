-- Overview pages that people put together themselves. Developer notes:
-- v2/docs/dev/overview-pages.md.
CREATE TABLE overview_pages (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Whose it is: only they change it.
    user_id    BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- Everyone who signs in can open it. They see their own hosts on it.
    shared     BOOLEAN NOT NULL DEFAULT false,
    -- What is on it and where: [{"show": "hosts", "style": "ring", "x": 0,
    -- "y": 0, "w": 3, "h": 4}], a note with "text", a graph with "graph".
    boxes      JSONB NOT NULL CHECK (jsonb_typeof(boxes) = 'array'),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX overview_pages_name ON overview_pages (user_id, lower(name));
