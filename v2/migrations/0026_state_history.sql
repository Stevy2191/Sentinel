-- When each check changed state (task E5), for a host's History tab and a
-- service's state history (E6). Written by the database whenever
-- check_status changes, so no code path can forget it. Rows older than
-- the `retention.state_history_days` setting are removed every hour.
CREATE TABLE state_changes (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- '' for the host check; a renamed service keeps its history.
    service     TEXT NOT NULL CHECK (length(service) <= 200),
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- NULL for the first result.
    old_state   TEXT,
    state       TEXT NOT NULL,
    -- 'soft' while the state is being retried, then 'hard'.
    state_type  TEXT NOT NULL CHECK (state_type IN ('soft', 'hard')),
    output      TEXT NOT NULL
);
CREATE INDEX state_changes_host_idx ON state_changes (host_id, id DESC);
CREATE INDEX state_changes_service_idx ON state_changes (host_id, service, id DESC);
CREATE INDEX state_changes_at_idx ON state_changes (at);

CREATE FUNCTION log_state_change() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    old_state TEXT;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.state = OLD.state AND NEW.state_type = OLD.state_type THEN
            RETURN NULL;
        END IF;
        old_state := NULLIF(OLD.state, 'PENDING');
    END IF;
    IF NEW.state <> 'PENDING' THEN
        INSERT INTO state_changes (host_id, service, old_state, state, state_type, output)
        VALUES (NEW.host_id, NEW.service, old_state, NEW.state, NEW.state_type, NEW.output);
    END IF;
    RETURN NULL;
END;
$$;

CREATE TRIGGER check_status_log_change
    AFTER INSERT OR UPDATE OF state, state_type ON check_status
    FOR EACH ROW EXECUTE FUNCTION log_state_change();

-- A host's configuration history also shows its settings and services.
CREATE INDEX config_changes_of_host_idx
    ON config_changes (((COALESCE(after, before) ->> 'host_id')), id DESC)
    WHERE object_type IN ('host_setting', 'service');
