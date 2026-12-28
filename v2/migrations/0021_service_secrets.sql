-- Sentinel 2, migration 0021: sealed secrets for services (task D6c).
--
-- Passwords, tokens and private keys a check needs (website sign-in,
-- client certificates). Each value is sealed by the server's key ring
-- (AES-256-GCM, base64) for the context 'service:<id>:<field>', so a value
-- copied to another service or field does not open. The API never returns
-- them, only which fields are set. Developer notes: v2/docs/dev/services.md.

ALTER TABLE services
    ADD COLUMN secrets JSONB NOT NULL DEFAULT '{}'
        CHECK (jsonb_typeof(secrets) = 'object');
