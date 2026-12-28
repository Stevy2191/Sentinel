-- Sentinel 2, migration 0007: invitations and password resets (task B7).
--
-- Both are one-use links sent by email. Only the SHA-256 of the link's
-- token is stored. An invitation holds the account to create; the account
-- is created when the invitation is accepted, in the same transaction that
-- marks it accepted (#19). Developer notes: v2/docs/dev/invitations.md.

CREATE TABLE invitations (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_hash       BYTEA NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    username         TEXT NOT NULL
                     CHECK (username ~ '^[A-Za-z0-9][A-Za-z0-9._@-]{0,63}$'),
    display_name     TEXT NOT NULL DEFAULT '' CHECK (length(display_name) <= 128),
    email            TEXT NOT NULL CHECK (length(email) <= 254 AND email ~ '^[^@\s]+@[^@\s]+$'),
    invited_by       BIGINT REFERENCES users (id) ON DELETE SET NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at       TIMESTAMPTZ NOT NULL,
    accepted_at      TIMESTAMPTZ,
    accepted_user_id BIGINT REFERENCES users (id) ON DELETE SET NULL,
    revoked_at       TIMESTAMPTZ
);

CREATE INDEX invitations_email ON invitations (lower(email));

CREATE TABLE password_resets (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_hash   BYTEA NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    user_id      BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    requested_ip INET,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    used_at      TIMESTAMPTZ
);

CREATE INDEX password_resets_user ON password_resets (user_id, created_at DESC);
CREATE INDEX password_resets_ip ON password_resets (requested_ip, created_at DESC);
