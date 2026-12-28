-- Sentinel 2, migration 0047: settings of alert channels (phase 2, D8), so
-- that messages can go out by Teams, Webex, ntfy, text message and webhook.
-- Developer notes: v2/docs/dev/alert-channels.md.

ALTER TABLE alert_channels
    -- What the kind needs, without secrets.
    ADD COLUMN settings JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    -- Its secrets: a JSON object sealed for `alert_channel:<id>`.
    ADD COLUMN secrets  BYTEA,
    -- Where messages to the channel itself go: a Webex space, an ntfy
    -- topic. Teams and webhooks need none.
    ADD COLUMN address  TEXT CHECK (length(address) BETWEEN 1 AND 254);

-- [{"label": "Open", "url": "https://..."}]: for channels that show links
-- as buttons. Email has them in its text.
ALTER TABLE notifications
    -- D2 may have added it first.
    ADD COLUMN IF NOT EXISTS links JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(links) = 'array');
CREATE INDEX notifications_channel ON notifications (channel_id, created_at) WHERE channel_id IS NOT NULL;
