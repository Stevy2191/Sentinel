-- Sentinel 2, migration 0004: sign-in sessions (task B2).
--
-- The browser holds a random token in an HttpOnly cookie; only its SHA-256
-- is stored, so a copy of the database cannot be used to sign in. A session
-- is valid while it has not expired (30 days, sliding), has been used within
-- the idle timeout, its user is not disabled, and the user's token_version
-- still equals the one recorded here (a password change, role change or
-- "sign out everywhere" bumps it). Developer notes: v2/docs/dev/sessions.md.

CREATE TABLE sessions (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_hash     BYTEA NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    user_id        BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_version  BIGINT NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at     TIMESTAMPTZ NOT NULL,
    -- Where it was created, for the user's list of sessions.
    source_ip      INET,
    user_agent     TEXT CHECK (length(user_agent) <= 256)
);

CREATE INDEX sessions_user ON sessions (user_id);
CREATE INDEX sessions_expires ON sessions (expires_at);
