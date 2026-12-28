-- Sentinel 2, migration 0005: multi-factor sign-in (task B3).
--
-- Every account signs in with a second step. Authenticator-app (TOTP)
-- secrets are sealed with the server's secret key before they are stored;
-- recovery codes are stored as SHA-256 hashes (they are 80-bit random).
-- Sessions start "waiting for MFA" after the password and become full
-- sessions after the second step. Developer notes: v2/docs/dev/mfa.md.

CREATE TABLE mfa_totp (
    user_id         BIGINT PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- KeyRing::seal output (context "mfa_totp:<user id>").
    secret_sealed   BYTEA NOT NULL,
    -- NULL until the user has entered one code from the new secret.
    confirmed_at    TIMESTAMPTZ,
    -- Highest 30-second step accepted; codes at or below it are refused,
    -- so a code cannot be used twice.
    last_used_step  BIGINT NOT NULL DEFAULT 0,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mfa_recovery_codes (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id     BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    code_hash   BYTEA NOT NULL CHECK (length(code_hash) = 32),
    used_at     TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, code_hash)
);

-- A session after the password, before the second step. It can only be
-- used to finish (or set up) MFA.
ALTER TABLE sessions ADD COLUMN mfa_pending BOOLEAN NOT NULL DEFAULT false;
-- When the second step was last passed in this session (step-up checks).
ALTER TABLE sessions ADD COLUMN mfa_at TIMESTAMPTZ;
