-- Sentinel 2, migration 0038: several messages in one (phase 2, D6).
--
-- Messages for the same address that are due at the same time go out as
-- one. Each stays its own row, so the log says who was told of what.
-- Developer notes: v2/docs/dev/alerts.md.

ALTER TABLE notifications
    -- The first of the messages it went out with; its own id when alone.
    ADD COLUMN batch_id BIGINT;
CREATE INDEX notifications_batch ON notifications (batch_id) WHERE batch_id IS NOT NULL;
-- What an address got lately.
CREATE INDEX notifications_sent_to ON notifications (channel_id, lower(address), finished_at)
    WHERE state = 'sent';
