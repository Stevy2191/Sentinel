-- Changes that wait to be looked at and activated together (phase 2, F3).
-- Developer notes: docs/dev/pending-changes.md.
CREATE TABLE pending_changes (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Who left it: a person, an API token, later an assistant (the name of
    -- then; no reference, so that it outlives them).
    by_kind    actor_kind NOT NULL,
    by_id      BIGINT,
    by_name    TEXT NOT NULL,
    -- What to do, sealed: it can hold a token of an alert channel.
    -- Forgotten once it is decided.
    op         TEXT,
    state      TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'activated', 'discarded')),
    decided_at TIMESTAMPTZ,
    decided_by TEXT,
    CONSTRAINT pending_changes_decided CHECK (
        (state = 'waiting') = (op IS NOT NULL)
        AND (state = 'waiting') = (decided_at IS NULL)
        AND (state = 'waiting') = (decided_by IS NULL)
    )
);
CREATE INDEX pending_changes_waiting ON pending_changes (id) WHERE state = 'waiting';
