-- Sentinel 2, migration 0048: which updates say that someone took a problem
-- (phase 2, D9), so that services with incidents of their own (SIGNL4,
-- PagerDuty) can mark theirs. Developer notes: v2/docs/dev/alert-channels.md.

ALTER TABLE notifications ADD COLUMN acknowledged BOOLEAN NOT NULL DEFAULT false;
