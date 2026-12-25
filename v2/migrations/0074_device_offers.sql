-- Sentinel 2, migration 0074: what a device offers to be watched, against
-- what is watched (phase 3, C3). Developer notes: v2/docs/dev/devices.md.

CREATE TABLE device_offers (
    host_id        BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- What a check of it has in its settings.
    metric         TEXT NOT NULL CHECK (length(metric) BETWEEN 1 AND 100),
    instance       TEXT NOT NULL DEFAULT '' CHECK (length(instance) <= 200),
    -- What a check of it would be called.
    name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 300),
    recommend      TEXT NOT NULL CHECK (recommend IS NOT NULL AND recommend IN ('watch', 'graph', 'offer')),
    -- Worth watching, and nobody has decided about it yet.
    is_new         BOOLEAN NOT NULL DEFAULT false,
    first_seen     TIMESTAMPTZ NOT NULL,
    -- The device does not have it any more.
    gone_at        TIMESTAMPTZ,
    -- Someone does not want to hear of it.
    ignored_at     TIMESTAMPTZ,
    ignored_by     TEXT CHECK (length(ignored_by) <= 200),
    ignored_reason TEXT NOT NULL DEFAULT '' CHECK (length(ignored_reason) <= 500),
    PRIMARY KEY (host_id, metric, instance),
    CHECK (ignored_at IS NULL OR NOT is_new)
);
CREATE INDEX device_offers_new ON device_offers (host_id) WHERE is_new;
CREATE INDEX device_offers_gone ON device_offers (gone_at) WHERE gone_at IS NOT NULL;

ALTER TABLE check_status
    -- What it looks at is not there any more. Any result takes this away.
    ADD COLUMN gone_at TIMESTAMPTZ;
CREATE INDEX check_status_gone ON check_status (host_id) WHERE gone_at IS NOT NULL;
