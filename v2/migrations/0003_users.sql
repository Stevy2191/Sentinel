-- Sentinel 2, migration 0003: user accounts (task B1).
--
-- Local accounts sign in with a password (Argon2id, PHC string); Active
-- Directory and Microsoft accounts (later phases) have no password here.
-- Roles and site scopes come with task B6, sessions with B2, MFA with B3.
-- Developer notes: v2/docs/dev/accounts.md.

CREATE TABLE users (
    id                    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Sign-in name. Unique without regard to case (index below).
    username              TEXT NOT NULL
                          CHECK (username ~ '^[A-Za-z0-9][A-Za-z0-9._@-]{0,63}$'),
    display_name          TEXT NOT NULL DEFAULT ''
                          CHECK (length(display_name) <= 128),
    email                 TEXT CHECK (email IS NULL OR (length(email) <= 254 AND email ~ '^[^@\s]+@[^@\s]+$')),
    source                TEXT NOT NULL DEFAULT 'local'
                          CHECK (source IS NOT NULL AND source IN ('local', 'ad', 'entra')),
    -- Argon2id PHC string; only local accounts have one.
    password_hash         TEXT,
    password_changed_at   TIMESTAMPTZ,
    -- Set by an admin reset: the next sign-in must pick a new password.
    must_change_password  BOOLEAN NOT NULL DEFAULT false,
    disabled              BOOLEAN NOT NULL DEFAULT false,
    -- Lockout: consecutive failures since the last success or lockout.
    failed_passwords      INTEGER NOT NULL DEFAULT 0 CHECK (failed_passwords >= 0),
    failed_mfa            INTEGER NOT NULL DEFAULT 0 CHECK (failed_mfa >= 0),
    locked_until          TIMESTAMPTZ,
    last_sign_in_at       TIMESTAMPTZ,
    -- Bumped to revoke every session and token of this user at once.
    token_version         BIGINT NOT NULL DEFAULT 0,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT users_local_password CHECK (
        (source = 'local') = (password_hash IS NOT NULL)
    )
);

CREATE UNIQUE INDEX users_username_lower ON users (lower(username));
CREATE UNIQUE INDEX users_email_lower ON users (lower(email)) WHERE email IS NOT NULL;

-- Earlier password hashes, to refuse reusing one of the last five.
CREATE TABLE password_history (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id    BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    hash       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX password_history_user ON password_history (user_id, id DESC);

-- The offline list of breached passwords (SHA-1 of the password), for
-- servers without internet access. Loaded with
-- `sentinel-server load-breached-passwords`.
CREATE TABLE breached_passwords (
    sha1 BYTEA PRIMARY KEY CHECK (length(sha1) = 20)
);
