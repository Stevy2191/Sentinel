-- Sentinel 2, migration 0012: API tokens (task B8, #71).
--
-- A token belongs to one user and acts as that user, limited by its scope
-- (read, write or admin); it can never do more than the user can do now.
-- Only the SHA-256 of the token is stored; the token is shown once.
-- Developer notes: v2/docs/dev/api-tokens.md.

CREATE TABLE api_tokens (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id       BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          TEXT NOT NULL
                  CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name)
                         AND name !~ '[[:cntrl:]]'),
    -- The first characters of the token, to recognize it in lists.
    prefix        TEXT NOT NULL CHECK (length(prefix) BETWEEN 4 AND 16),
    token_hash    BYTEA NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    scope         TEXT NOT NULL CHECK (scope IS NOT NULL AND scope IN ('read', 'write', 'admin')),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Every token expires.
    expires_at    TIMESTAMPTZ NOT NULL,
    last_used_at  TIMESTAMPTZ,
    last_used_ip  INET,
    revoked_at    TIMESTAMPTZ,
    CHECK (expires_at > created_at)
);
CREATE INDEX api_tokens_user ON api_tokens (user_id);
