-- Session revocation and account-level sign-in limits (issues #13, #15).
--
-- token_version: copied into every sign-in token. Bumping it ends every
-- session the user has (password change or reset, role change, "sign out
-- everywhere"); tokens carrying an older number are refused.
--
-- failed_login_count / login_locked_until and failed_mfa_count /
-- mfa_locked_until: per-account counters that do not depend on the client
-- IP, so rotating addresses does not buy more guesses.
--
-- last_totp_step: the 30-second step of the last TOTP code accepted, so the
-- same code cannot be used twice.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS token_version      INTEGER     NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS failed_login_count INTEGER     NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS login_locked_until TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS failed_mfa_count   INTEGER     NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS mfa_locked_until   TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_totp_step     BIGINT      NOT NULL DEFAULT 0;
