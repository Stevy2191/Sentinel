-- Sentinel 2, migration 0039: acknowledge from the message (phase 2, D10).
--
-- The link itself is signed and stored nowhere; this makes it work once.
-- Developer notes: v2/docs/dev/alerts.md.

ALTER TABLE notifications
    -- On the first message of a batch (id = batch_id): its link was used.
    ADD COLUMN ack_link_used_at TIMESTAMPTZ;
