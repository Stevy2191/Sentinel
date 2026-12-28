-- Sentinel 2, migration 0010: first-run setup (task B5).
--
-- One row. While no account exists, `/setup` creates the first admin;
-- it asks for a one-use setup code the server prints to its log, so
-- nobody else who reaches the page first can claim the server. The admin
-- then finishes the optional steps (server basics, first devices,
-- alerts) or skips them. Developer notes: v2/docs/dev/first-run-setup.md.

CREATE TABLE first_run (
    id                  SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    -- SHA-256 of the current setup code (normalized), while one is open.
    code_hash           BYTEA CHECK (code_hash IS NULL OR length(code_hash) = 32),
    -- Wrong codes since the current one was made; the code is replaced
    -- after five.
    failed_codes        INTEGER NOT NULL DEFAULT 0 CHECK (failed_codes >= 0),
    -- The first admin, once created. B6 gives this account the Admin role.
    admin_user_id       BIGINT REFERENCES users (id) ON DELETE SET NULL,
    account_created_at  TIMESTAMPTZ,
    completed_at        TIMESTAMPTZ,
    CONSTRAINT first_run_done_after_account CHECK (
        completed_at IS NULL OR account_created_at IS NOT NULL
    )
);

-- A database that already has accounts (made before this migration) is
-- set up.
INSERT INTO first_run (id, account_created_at, completed_at)
SELECT 1, now(), now() WHERE EXISTS (SELECT 1 FROM users)
UNION ALL
SELECT 1, NULL, NULL WHERE NOT EXISTS (SELECT 1 FROM users);
