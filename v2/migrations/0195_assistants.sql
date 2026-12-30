-- Sentinel 2, migration 0195: AI assistants, and the changes that they
-- propose. An assistant has a name and a key of its own; it is nobody's
-- account. Its proposals wait until an administrator says yes or no.
-- Developer notes: v2/docs/dev/ai-assistants.md.

ALTER TYPE actor_kind ADD VALUE 'assistant';

CREATE TABLE assistants (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name          TEXT NOT NULL
                  CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name)
                         AND name !~ '[[:cntrl:]]'),
    -- SHA-256 of its key; the key is shown once.
    key_hash      BYTEA NOT NULL UNIQUE CHECK (octet_length(key_hash) = 32),
    -- False: shut out.
    enabled       BOOLEAN NOT NULL DEFAULT true,
    -- False: it only looks.
    may_propose   BOOLEAN NOT NULL DEFAULT false,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Since when it may connect with this key.
    enabled_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ,
    last_seen_ip  INET
);
CREATE UNIQUE INDEX assistants_name ON assistants (lower(name));

CREATE TABLE assistant_proposals (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Null once the assistant is removed.
    assistant_id BIGINT REFERENCES assistants (id) ON DELETE SET NULL,
    -- Its name at the time.
    app        TEXT NOT NULL CHECK (length(app) BETWEEN 1 AND 100),
    title      TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    why        TEXT NOT NULL CHECK (length(why) <= 4000),
    -- What to do, and what it was about when it was proposed; sealed. Gone
    -- once decided: `outcome` says what happened.
    steps      TEXT,
    state      TEXT NOT NULL DEFAULT 'waiting'
               CHECK (state IN ('waiting', 'running', 'done', 'failed', 'rejected', 'expired')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    decided_at TIMESTAMPTZ,
    -- What the person said with a no, for the assistant.
    answer     TEXT CHECK (length(answer) <= 1000),
    -- How each step went: [{"operation", "status", "ok", "id", "name", "message"}].
    outcome    JSONB CHECK (jsonb_typeof(outcome) = 'array'),
    CHECK ((state = 'waiting') = (decided_at IS NULL)),
    CHECK (state NOT IN ('waiting', 'running') OR steps IS NOT NULL)
);
CREATE INDEX assistant_proposals_assistant ON assistant_proposals (assistant_id, id DESC);
CREATE INDEX assistant_proposals_waiting ON assistant_proposals (expires_at) WHERE state = 'waiting';
