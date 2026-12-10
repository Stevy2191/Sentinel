-- Sentinel 2, migration 0009: hosts (task C2).
--
-- One host model for everything Sentinel watches (switches, servers,
-- websites, ...). Each host lives in one folder; a folder with hosts
-- cannot be deleted. Developer notes: v2/docs/dev/hosts.md.

CREATE TABLE hosts (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    folder_id     BIGINT NOT NULL REFERENCES folders (id) ON DELETE RESTRICT,
    name          TEXT NOT NULL
                  CHECK (length(name) BETWEEN 1 AND 128 AND name = btrim(name)
                         AND name !~ '[[:cntrl:]]'),
    dns_name      TEXT CHECK (dns_name IS NULL OR
                              (length(dns_name) <= 253 AND dns_name = lower(dns_name))),
    address       INET,
    -- More addresses (other interfaces, IPv6); never the primary one.
    addresses     INET[] NOT NULL DEFAULT '{}' CHECK (cardinality(addresses) <= 32),
    -- How Sentinel decides the host is up.
    check_mode    TEXT NOT NULL DEFAULT 'icmp'
                  CHECK (check_mode IS NOT NULL AND check_mode IN ('icmp', 'agent', 'tcp', 'none')),
    check_port    INTEGER CHECK (check_port IS NULL OR check_port BETWEEN 1 AND 65535),
    -- Which of address and DNS name the host check uses.
    check_target  TEXT NOT NULL DEFAULT 'address'
                  CHECK (check_target IS NOT NULL AND check_target IN ('address', 'dns_name')),
    notes         TEXT NOT NULL DEFAULT '' CHECK (length(notes) <= 20000),
    -- [{"title": ..., "url": ...}], checked by the server.
    links         JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(links) = 'array'),
    state         TEXT NOT NULL DEFAULT 'enabled'
                  CHECK (state IS NOT NULL AND state IN ('enabled', 'disabled', 'paused')),
    state_note    TEXT NOT NULL DEFAULT '' CHECK (length(state_note) <= 500),
    state_since   TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT hosts_tcp_port CHECK ((check_mode = 'tcp') = (check_port IS NOT NULL)),
    -- ICMP and TCP checks need something to reach.
    CONSTRAINT hosts_check_target CHECK (
        check_mode IN ('agent', 'none')
        OR (check_target = 'address' AND address IS NOT NULL)
        OR (check_target = 'dns_name' AND dns_name IS NOT NULL)
    )
);

-- Host names are unique, without regard to case.
CREATE UNIQUE INDEX hosts_name ON hosts (lower(name));
CREATE INDEX hosts_folder ON hosts (folder_id);
CREATE INDEX hosts_address ON hosts (address);

-- Paused periods, so availability can leave them out (#30). One open
-- period per host, while it is paused.
CREATE TABLE host_pauses (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at    TIMESTAMPTZ CHECK (ended_at IS NULL OR ended_at >= started_at),
    note        TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 500)
);
CREATE UNIQUE INDEX host_pauses_open ON host_pauses (host_id) WHERE ended_at IS NULL;
CREATE INDEX host_pauses_host ON host_pauses (host_id, started_at);

-- Inherited settings overridden on one host (the "host" layer of the
-- resolver; keys checked by the server).
CREATE TABLE host_settings (
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    key         TEXT NOT NULL CHECK (key ~ '^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$'),
    value       JSONB NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (host_id, key)
);
