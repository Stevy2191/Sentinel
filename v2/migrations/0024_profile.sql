-- Sentinel 2, migration 0024: your profile (task E3b).
--
-- What each person picks for themselves (theme, time zone, start page...).
-- A JSON object, because only the web UI reads it; the server checks every
-- value before storing it (sentinel-server, accounts/preferences.rs).
ALTER TABLE users ADD COLUMN preferences JSONB NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(preferences) = 'object');

-- Replacing the authenticator app: the new secret waits here, sealed like
-- the current one, which keeps working until a code from the new one is
-- entered.
ALTER TABLE mfa_totp ADD COLUMN replacement_sealed BYTEA;
