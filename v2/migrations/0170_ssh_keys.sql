-- The identities of devices Sentinel signed in to over SSH (phase 4, G1).
-- The first one is remembered. When another shows up, no password is sent
-- until a person accepts it. See v2/docs/dev/config-backup.md.

CREATE TABLE ssh_keys (
    host_id         BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    -- `ssh-ed25519`, `ssh-rsa`, ...
    kind            TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 100),
    -- `SHA256:...`.
    fingerprint     TEXT NOT NULL CHECK (length(fingerprint) BETWEEN 1 AND 100),
    first_seen_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Another one, seen since; gone when the first is back.
    new_kind        TEXT CHECK (length(new_kind) BETWEEN 1 AND 100),
    new_fingerprint TEXT CHECK (length(new_fingerprint) BETWEEN 1 AND 100),
    new_seen_at     TIMESTAMPTZ,
    CHECK (num_nulls(new_kind, new_fingerprint, new_seen_at) IN (0, 3))
);
