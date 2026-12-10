-- Sentinel 2, migration 0006: passkeys (task B4).
--
-- A passkey (WebAuthn credential: Windows Hello, a phone, a security key)
-- can sign a user in on its own, or be the second step after a password.
-- The browser identifies the user by an opaque random id (webauthn_id),
-- never by the database id or name. Ceremony state (the challenge sent to
-- the browser) is kept here for five minutes so any server process can
-- finish it. Developer notes: v2/docs/dev/passkeys.md.

ALTER TABLE users ADD COLUMN webauthn_id UUID NOT NULL UNIQUE DEFAULT gen_random_uuid();

CREATE TABLE passkeys (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id       BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    cred_id       BYTEA NOT NULL UNIQUE,
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- webauthn-rs Passkey (public key, counter, flags). No secrets.
    credential    JSONB NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at  TIMESTAMPTZ
);

CREATE INDEX passkeys_user ON passkeys (user_id);

CREATE TABLE passkey_ceremonies (
    -- Random, sent to the browser and back.
    id          TEXT PRIMARY KEY CHECK (length(id) BETWEEN 32 AND 64),
    kind        TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN ('register', 'verify', 'sign_in')),
    user_id     BIGINT REFERENCES users (id) ON DELETE CASCADE,
    state       JSONB NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL
);
