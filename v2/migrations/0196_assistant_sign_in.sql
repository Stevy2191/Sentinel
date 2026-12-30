-- Sentinel 2, migration 0196: AI apps that take no key, such as Claude on
-- the web and on the phone, sign in (OAuth 2.1). An administrator allows it
-- once; the app then has an assistant of its own, like one with a key.
-- Developer notes: v2/docs/dev/ai-assistants.md.

-- Null: it signs in and has tokens instead.
ALTER TABLE assistants ALTER COLUMN key_hash DROP NOT NULL;

-- What an app gets after a yes, and gives back once for its tokens.
CREATE TABLE assistant_codes (
    -- SHA-256, like all below.
    hash         BYTEA PRIMARY KEY CHECK (octet_length(hash) = 32),
    assistant_id BIGINT NOT NULL REFERENCES assistants (id) ON DELETE CASCADE,
    client_hash  BYTEA NOT NULL CHECK (octet_length(client_hash) = 32),
    redirect_uri TEXT NOT NULL CHECK (length(redirect_uri) <= 2000),
    -- PKCE, S256.
    challenge    TEXT NOT NULL CHECK (length(challenge) = 43),
    expires_at   TIMESTAMPTZ NOT NULL
);
CREATE INDEX assistant_codes_assistant ON assistant_codes (assistant_id);

CREATE TABLE assistant_tokens (
    hash         BYTEA PRIMARY KEY CHECK (octet_length(hash) = 32),
    assistant_id BIGINT NOT NULL REFERENCES assistants (id) ON DELETE CASCADE,
    client_hash  BYTEA NOT NULL CHECK (octet_length(client_hash) = 32),
    -- True: gets new tokens. False: asks at /mcp.
    refresh      BOOLEAN NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    -- When a refresh token was used. Used again later, somebody else has it.
    used_at      TIMESTAMPTZ
);
CREATE INDEX assistant_tokens_assistant ON assistant_tokens (assistant_id);
