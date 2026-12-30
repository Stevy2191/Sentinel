-- Sentinel 2, migration 0195: changes that an AI assistant proposes. They
-- wait until the person it works for says yes or no. Developer notes:
-- v2/docs/dev/ai-assistants.md.

CREATE TABLE assistant_proposals (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Whom the assistant works for; only this person decides.
    user_id    BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The assistant: the name of its token.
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
-- A token that only an assistant can use.
ALTER TABLE api_tokens DROP CONSTRAINT api_tokens_scope_check;
ALTER TABLE api_tokens ADD CONSTRAINT api_tokens_scope_check
    CHECK (scope IS NOT NULL AND scope IN ('read', 'write', 'assistant', 'admin'));
CREATE INDEX assistant_proposals_user ON assistant_proposals (user_id, id DESC);
CREATE INDEX assistant_proposals_waiting ON assistant_proposals (expires_at) WHERE state = 'waiting';
