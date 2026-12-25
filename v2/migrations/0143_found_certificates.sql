-- Sentinel 2, migration 0143: scans that also look for TLS certificates
-- (phase 4, E8). Developer notes: v2/docs/dev/discovery.md.

ALTER TABLE scans ADD COLUMN certificates BOOLEAN NOT NULL DEFAULT false;

-- What a port showed last. Those of hosts too: which one is asked when it
-- is read, by its address.
CREATE TABLE found_certificates (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    address     INET NOT NULL,
    port        INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    -- The name that was asked for: that of the host, or its address.
    name        TEXT NOT NULL CHECK (length(name) <= 255),
    -- All of the text in these comes from the network.
    subject     TEXT NOT NULL,
    issuer      TEXT NOT NULL,
    names       TEXT[] NOT NULL DEFAULT '{}',
    not_after   TIMESTAMPTZ NOT NULL,
    -- Such as RSA 2048.
    key         TEXT NOT NULL,
    weak        TEXT[] NOT NULL DEFAULT '{}',
    self_signed BOOLEAN NOT NULL,
    -- Why it is not trusted for that name.
    problem     TEXT,
    scan_id     BIGINT REFERENCES scans (id) ON DELETE SET NULL,
    first_seen  TIMESTAMPTZ NOT NULL,
    last_seen   TIMESTAMPTZ NOT NULL,
    UNIQUE (address, port)
);
CREATE INDEX found_certificates_scan ON found_certificates (scan_id) WHERE scan_id IS NOT NULL;
