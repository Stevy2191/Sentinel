-- Sentinel 2, migration 0200: agents on servers, and how they are let in
-- (phase 5, B1). Developer notes: v2/docs/dev/agent.md.

-- The key the server signs its answers with. One row, made at first use.
CREATE TABLE agent_server_key (
    only_one    BOOLEAN PRIMARY KEY DEFAULT true CHECK (only_one),
    public_key  BYTEA NOT NULL CHECK (octet_length(public_key) = 32),
    -- The private half, sealed with the secret key.
    sealed      BYTEA NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- What an administrator gives to an installer. Only the SHA-256 is kept.
CREATE TABLE agent_tokens (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    prefix      TEXT NOT NULL CHECK (length(prefix) BETWEEN 4 AND 16),
    token_hash  BYTEA NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    -- Where new hosts go.
    folder_id   BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    -- Only for this host, when it was made for one.
    host_id     BIGINT REFERENCES hosts (id) ON DELETE CASCADE,
    max_uses    INTEGER NOT NULL CHECK (max_uses BETWEEN 1 AND 1000),
    uses        INTEGER NOT NULL DEFAULT 0 CHECK (uses BETWEEN 0 AND max_uses),
    -- Addresses it may be used from; empty for any.
    networks    CIDR[] NOT NULL DEFAULT '{}' CHECK (cardinality(networks) <= 32),
    -- It stops working when this account is disabled or removed.
    created_by  BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at  TIMESTAMPTZ NOT NULL,
    revoked_at  TIMESTAMPTZ,
    CHECK (expires_at > created_at),
    CHECK (host_id IS NULL OR max_uses = 1)
);

CREATE TABLE agents (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    public_key    BYTEA NOT NULL UNIQUE CHECK (octet_length(public_key) = 32),
    -- waiting: for a person. trusted. revoked. renew: must make a new key,
    -- and then waits with that one.
    state         TEXT NOT NULL CHECK (state IN ('waiting', 'trusted', 'revoked', 'renew')),
    -- Why it is in this state, where there is something to say.
    reason        TEXT NOT NULL DEFAULT '' CHECK (length(reason) <= 40),
    state_since   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The host it reports for; not known while it waits.
    host_id       BIGINT REFERENCES hosts (id) ON DELETE CASCADE,
    -- While it waits: the host it may be, and what says so.
    match_host_id BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    match_by      TEXT CHECK (match_by IN ('token', 'uuid', 'mac', 'name')),
    -- What it says about its machine.
    version       TEXT NOT NULL,
    hostname      TEXT NOT NULL,
    os            TEXT NOT NULL CHECK (os IN ('linux', 'windows', 'unknown')),
    os_name       TEXT NOT NULL,
    kernel        TEXT NOT NULL,
    arch          TEXT NOT NULL,
    -- The same for both byte orders that systems write it in.
    machine_uuid  UUID,
    macs          MACADDR[] NOT NULL DEFAULT '{}',
    address       INET,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (state NOT IN ('trusted', 'renew') OR host_id IS NOT NULL),
    CHECK (state <> 'waiting' OR host_id IS NULL)
);
-- A host has one agent.
CREATE UNIQUE INDEX agents_one_per_host ON agents (host_id) WHERE state = 'trusted';
CREATE INDEX agents_host ON agents (host_id);
CREATE INDEX agents_match_host ON agents (match_host_id) WHERE match_host_id IS NOT NULL;
CREATE INDEX agents_uuid ON agents (machine_uuid) WHERE machine_uuid IS NOT NULL;
CREATE INDEX agents_macs ON agents USING gin (macs);

-- The starts of an agent, newest last; a few are kept. An earlier one that
-- speaks after a later one means that two machines have one key.
CREATE TABLE agent_runs (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    agent_id     BIGINT NOT NULL REFERENCES agents (id) ON DELETE CASCADE,
    run          BIGINT NOT NULL,
    -- The last numbers taken; Wait counts apart from the others.
    last_number  BIGINT NOT NULL DEFAULT 0,
    last_wait    BIGINT NOT NULL DEFAULT 0,
    -- The agent's own clock at its first message, in milliseconds.
    began        BIGINT NOT NULL,
    address      INET,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (agent_id, run)
);
