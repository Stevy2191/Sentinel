-- Sentinel 2, migration 0022: push (heartbeat) checks (task D8).
--
-- A push service reports in by itself: a cron job, backup or script calls
-- its secret URL. Only the SHA-256 of the URL's token is stored, so a
-- database copy cannot be used to send pings. push_last_at is when the
-- last ping arrived; the stale sweep turns the service CRITICAL once it is
-- later than its period plus grace. Developer notes: v2/docs/dev/push.md.

ALTER TABLE services
    ADD COLUMN push_token_hash BYTEA
        CHECK (push_token_hash IS NULL OR length(push_token_hash) = 32),
    ADD COLUMN push_last_at TIMESTAMPTZ;

CREATE UNIQUE INDEX services_push_token ON services (push_token_hash)
    WHERE push_token_hash IS NOT NULL;
