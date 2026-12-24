-- Sentinel 2, migration 0083: retired hosts (phase 3, I2). A host that is
-- down for longer than the setting hosts.retired_after_days is offered for
-- removal; a person decides. Developer notes: v2/docs/dev/retired-hosts.md.

-- When somebody chose to keep it although it was down. That holds until it
-- has been up again.
ALTER TABLE hosts ADD COLUMN kept_at TIMESTAMPTZ;
