-- Sentinel 2, migration 0037: what alerts say (phase 2, D2).
--
-- The texts Sentinel comes with are in the code, so a later version can
-- improve them; here is only what an administrator changed. Developer
-- notes: v2/docs/dev/alerts.md.

CREATE TABLE alert_templates (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- NULL: every channel that has none of its own.
    channel_id BIGINT REFERENCES alert_channels (id) ON DELETE CASCADE,
    event      TEXT NOT NULL CHECK (event IN
                   ('problem', 'repeat', 'recovery', 'acknowledged', 'worse', 'comment')),
    subject    TEXT NOT NULL CHECK (length(subject) BETWEEN 1 AND 200),
    body       TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 5000),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT alert_templates_one UNIQUE NULLS NOT DISTINCT (channel_id, event)
);

ALTER TABLE notifications
    -- What to open: [{"label": "Open the problem", "url": "https://..."}].
    -- Each channel shows them its own way, so they are not in the text.
    ADD COLUMN IF NOT EXISTS links JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(links) = 'array'),
    -- What the macros stood for: {"HOST.NAME": "core-sw-01"}. For webhooks.
    ADD COLUMN IF NOT EXISTS macros JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(macros) = 'object');
