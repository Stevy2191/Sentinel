-- Sentinel 2, migration 0067: what is known of a device besides its checks
-- (phase 3, B4). Values that are kept as graphs are ordinary series of the
-- service `@device`, so that they outlive every check that looks at them.
-- Developer notes: v2/docs/dev/devices.md.

-- A port, with an id that never changes. It is recognized by `key` (its
-- name), then by its MAC address, never by its number, which a restart can
-- change. Series have the id as their instance.
CREATE TABLE interfaces (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- ifName, or what comes closest on a device without it.
    key          TEXT NOT NULL CHECK (length(key) BETWEEN 1 AND 200),
    name         TEXT NOT NULL CHECK (length(name) <= 200),
    -- ifDescr: often the long name.
    long_name    TEXT NOT NULL DEFAULT '' CHECK (length(long_name) <= 255),
    -- ifAlias: what people wrote on the switch.
    description  TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 255),
    mac          MACADDR,
    -- The number now; NULL when the port is gone.
    if_index     BIGINT CHECK (if_index > 0),
    -- IANAifType.
    if_type      INTEGER,
    speed_bps    BIGINT CHECK (speed_bps >= 0),
    admin_status TEXT NOT NULL DEFAULT 'unknown'
                 CHECK (admin_status IS NOT NULL AND admin_status IN ('up', 'down', 'testing', 'unknown')),
    oper_status  TEXT NOT NULL DEFAULT 'unknown'
                 CHECK (oper_status IS NOT NULL AND oper_status IN
                    ('up', 'down', 'testing', 'unknown', 'dormant', 'not_present', 'lower_layer_down')),
    first_seen   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen    TIMESTAMPTZ NOT NULL DEFAULT now(),
    gone_at      TIMESTAMPTZ,
    UNIQUE (host_id, key),
    CHECK ((gone_at IS NULL) = (if_index IS NOT NULL))
);
CREATE UNIQUE INDEX interfaces_number ON interfaces (host_id, if_index) WHERE if_index IS NOT NULL;

-- Which number a port had when: flows and traps say only the number.
CREATE TABLE interface_numbers (
    interface_id BIGINT NOT NULL REFERENCES interfaces (id) ON DELETE CASCADE,
    if_index     BIGINT NOT NULL,
    since        TIMESTAMPTZ NOT NULL,
    until        TIMESTAMPTZ,
    PRIMARY KEY (interface_id, since),
    CHECK (until > since)
);
CREATE UNIQUE INDEX interface_numbers_now ON interface_numbers (interface_id) WHERE until IS NULL;

-- Every value read from a device: how it is now and its range of about a
-- day. Not in the write-ahead log: after a crash the next polls fill it
-- again, and nothing people chose is in here.
CREATE UNLOGGED TABLE device_values (
    host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    metric     TEXT NOT NULL CHECK (metric ~ '^[a-z0-9][a-z0-9_.]{0,99}$'),
    -- Interface id, sensor name; '' when there is one.
    instance   TEXT NOT NULL DEFAULT '' CHECK (length(instance) <= 200),
    -- What people call it, when the metric alone does not say.
    label      TEXT NOT NULL DEFAULT '' CHECK (length(label) <= 200),
    kind       TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN ('gauge', 'counter', 'text')),
    unit       TEXT NOT NULL DEFAULT '' CHECK (length(unit) <= 20),
    value      DOUBLE PRECISION,
    text       TEXT CHECK (length(text) <= 2000),
    low        DOUBLE PRECISION,
    high       DOUBLE PRECISION,
    at         TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (host_id, metric, instance),
    CHECK ((value IS NULL) <> (text IS NULL))
) WITH (fillfactor = 80);

-- What a device consists of: `device` is itself, others are modules, power
-- supplies, optics.
CREATE TABLE host_inventory (
    host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    item       TEXT NOT NULL CHECK (length(item) BETWEEN 1 AND 200),
    -- {"vendor": "...", "model": "...", "serial": "..."}: text only.
    facts      JSONB NOT NULL CHECK (jsonb_typeof(facts) = 'object'),
    first_seen TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen  TIMESTAMPTZ NOT NULL DEFAULT now(),
    gone_at    TIMESTAMPTZ,
    PRIMARY KEY (host_id, item)
);

-- One row for each fact that changed. `field` is '' when the item itself
-- came (`after` is '') or went.
CREATE TABLE host_inventory_changes (
    id      BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    item    TEXT NOT NULL,
    field   TEXT NOT NULL,
    before  TEXT,
    after   TEXT,
    at      TIMESTAMPTZ NOT NULL,
    CHECK (before IS DISTINCT FROM after)
);
CREATE INDEX host_inventory_changes_host ON host_inventory_changes (host_id, at DESC);
