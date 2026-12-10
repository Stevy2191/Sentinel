-- Sentinel 2, migration 0002: the audit log's hash chain, and the diff
-- column for config_changes.
--
-- Every audit_log row is chained to the one before it:
--   hash = SHA-256(prev_hash || canonical JSON of the row)
-- The chain is built by a trigger, so no insert path (application or plain
-- SQL) can add a row without it. audit_log_verify() walks the chain and
-- reports the first row that does not match. Developer notes:
-- v2/docs/dev/audit-log.md.

-- Position in the chain, assigned under a lock. Identity ids are handed
-- out before the lock is taken, so they can commit out of order; chain_seq
-- never does.
ALTER TABLE audit_log ADD COLUMN chain_seq BIGINT NOT NULL UNIQUE;

-- The canonical form that is hashed. jsonb prints keys in a fixed order,
-- and the time is printed in UTC with microseconds, so the same row always
-- gives the same text.
CREATE FUNCTION audit_log_canonical(r audit_log) RETURNS bytea
LANGUAGE sql STABLE AS $$
    SELECT convert_to(jsonb_build_object(
        'v', 1,
        'seq', r.chain_seq,
        'id', r.id,
        'at', to_char(r.at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
        'actor_kind', r.actor_kind::text,
        'actor_id', r.actor_id,
        'actor_name', r.actor_name,
        'action', r.action,
        'outcome', r.outcome,
        'target_type', r.target_type,
        'target_id', r.target_id,
        'source_ip', host(r.source_ip),
        'request_id', r.request_id,
        'detail', r.detail
    )::text, 'UTF8')
$$;

CREATE FUNCTION audit_log_chain() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    last_seq  BIGINT;
    last_hash BYTEA;
BEGIN
    -- One writer at a time extends the chain; held until commit.
    PERFORM pg_advisory_xact_lock(hashtext('sentinel.audit_log.chain'));
    SELECT chain_seq, hash INTO last_seq, last_hash
        FROM audit_log ORDER BY chain_seq DESC LIMIT 1;
    NEW.chain_seq := COALESCE(last_seq, 0) + 1;
    NEW.prev_hash := COALESCE(last_hash, '\x0000000000000000000000000000000000000000000000000000000000000000'::bytea);
    -- The server's clock, not the client's, so rows cannot be backdated.
    NEW.at := clock_timestamp();
    NEW.hash := sha256(NEW.prev_hash || audit_log_canonical(NEW));
    RETURN NEW;
END;
$$;

CREATE TRIGGER audit_log_chain
    BEFORE INSERT ON audit_log
    FOR EACH ROW EXECUTE FUNCTION audit_log_chain();

-- Walks the chain in order. Returns no rows when it is intact, otherwise
-- the first broken row and why: 'gap' (a row is missing), 'link' (prev_hash
-- does not match the row before) or 'hash' (the row was changed).
CREATE FUNCTION audit_log_verify()
RETURNS TABLE (chain_seq BIGINT, problem TEXT)
LANGUAGE plpgsql STABLE AS $$
DECLARE
    r         audit_log;
    want_seq  BIGINT := 1;
    want_prev BYTEA := '\x0000000000000000000000000000000000000000000000000000000000000000'::bytea;
BEGIN
    FOR r IN SELECT * FROM audit_log a ORDER BY a.chain_seq LOOP
        IF r.chain_seq <> want_seq THEN
            chain_seq := want_seq; problem := 'gap'; RETURN NEXT; RETURN;
        END IF;
        IF r.prev_hash <> want_prev THEN
            chain_seq := r.chain_seq; problem := 'link'; RETURN NEXT; RETURN;
        END IF;
        IF r.hash <> sha256(r.prev_hash || audit_log_canonical(r)) THEN
            chain_seq := r.chain_seq; problem := 'hash'; RETURN NEXT; RETURN;
        END IF;
        want_seq := want_seq + 1;
        want_prev := r.hash;
    END LOOP;
END;
$$;

-- config_changes: the changed fields, computed by the server when the
-- change is recorded, for the History views.
ALTER TABLE config_changes ADD COLUMN diff JSONB NOT NULL DEFAULT '[]'::jsonb;
