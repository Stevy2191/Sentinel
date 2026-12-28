-- Sentinel 2, migration 0100: the network map (phase 4, C5). What a map of a
-- folder remembers, so that things stay where they are, and the drawing made
-- from it. Developer notes: v2/docs/dev/network-map.md.

CREATE TABLE maps (
    -- Everything in this folder and below it.
    folder_id    BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    -- What is on it and how much is folded: each has places of its own.
    variant      TEXT NOT NULL CHECK (length(variant) BETWEEN 1 AND 40),
    -- What was drawn; another one means that it has to be drawn again.
    signature    TEXT NOT NULL CHECK (length(signature) <= 100),
    places       JSONB NOT NULL,
    drawing      JSONB NOT NULL,
    -- Goes up with every new drawing.
    version      BIGINT NOT NULL DEFAULT 1,
    -- Why it is only a grid of boxes, when it is.
    fault        TEXT CHECK (length(fault) <= 1000),
    -- The places before someone tidied up, to go back to.
    places_before JSONB,
    tidied_at    TIMESTAMPTZ,
    tidied_by    TEXT CHECK (length(tidied_by) <= 200),
    drawn_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- A map that nobody looks at is not kept up to date.
    looked_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (folder_id, variant),
    CHECK ((places_before IS NULL) = (tidied_at IS NULL))
);
