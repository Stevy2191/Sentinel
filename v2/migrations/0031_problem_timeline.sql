-- Sentinel 2, migration 0031: working on problems (phase 2, B1 to B3).
--
-- problem_events is a problem's timeline: the database itself writes when
-- one opened, changed severity and closed, so no code path can forget it
-- (as with state_changes); the server adds what people did. problems gets
-- what a person decided about it, apart from what the check says.
-- Developer notes: v2/docs/dev/problems.md.

ALTER TABLE problems
    -- A severity set by hand; it holds until the check's own state changes.
    ADD COLUMN own_severity TEXT CHECK (own_severity IS NULL OR own_severity IN
                        ('information', 'warning', 'average', 'high', 'disaster')),
    -- Who took it, and whether that lasts until it closes (sticky) or only
    -- until the check's next state. People are snapshots, as in the audit log.
    ADD COLUMN acked_at TIMESTAMPTZ,
    ADD COLUMN acked_by_id BIGINT,
    ADD COLUMN acked_by TEXT,
    ADD COLUMN ack_sticky BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN ack_stops_escalation BOOLEAN NOT NULL DEFAULT true,
    -- Nobody is told until then.
    ADD COLUMN suppressed_until TIMESTAMPTZ,
    ADD COLUMN ticket TEXT CHECK (ticket IS NULL OR length(ticket) BETWEEN 1 AND 100),
    ADD COLUMN ticket_url TEXT CHECK (ticket_url IS NULL OR length(ticket_url) <= 2000),
    -- Closed by hand by; NULL when it recovered by itself.
    ADD COLUMN closed_by_id BIGINT,
    ADD COLUMN closed_by TEXT,
    ADD CONSTRAINT problems_ack CHECK ((acked_at IS NULL) = (acked_by IS NULL));

ALTER TABLE problems
    ADD COLUMN shown_severity TEXT NOT NULL GENERATED ALWAYS AS (coalesce(own_severity, severity)) STORED;

CREATE INDEX problems_closed ON problems (closed_at DESC) WHERE closed_at IS NOT NULL;
CREATE INDEX problems_key ON problems (host_id, service, trigger, opened_at DESC);

CREATE TABLE problem_events (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    problem_id  BIGINT NOT NULL REFERENCES problems (id) ON DELETE CASCADE,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    kind        TEXT NOT NULL CHECK (kind IS NOT NULL AND kind IN
                    ('opened', 'severity', 'closed', 'acknowledged', 'unacknowledged', 'comment',
                     'suppressed', 'unsuppressed', 'ticket')),
    -- NULL: Sentinel itself.
    actor_id    BIGINT,
    actor       TEXT,
    -- What the check said, or what the person wrote.
    text        TEXT NOT NULL DEFAULT '' CHECK (length(text) <= 10000),
    detail      JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(detail) = 'object')
);
CREATE INDEX problem_events_problem ON problem_events (problem_id, id);

-- Problems from before.
INSERT INTO problem_events (problem_id, at, kind, text, detail)
SELECT id, opened_at, 'opened', left(CASE WHEN closed_at IS NULL THEN output ELSE '' END, 10000),
       jsonb_build_object('severity', severity)
FROM problems ORDER BY opened_at, id;
INSERT INTO problem_events (problem_id, at, kind, text)
SELECT id, closed_at, 'closed', left(close_note, 10000)
FROM problems WHERE closed_at IS NOT NULL ORDER BY closed_at, id;

CREATE FUNCTION log_problem_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO problem_events (problem_id, at, kind, text, detail)
        VALUES (NEW.id, NEW.opened_at, 'opened', left(NEW.output, 10000),
                jsonb_build_object('severity', NEW.severity));
    ELSE
        -- One set by hand is logged by the server, with who did it.
        IF NEW.shown_severity <> OLD.shown_severity AND NEW.own_severity IS NULL THEN
            INSERT INTO problem_events (problem_id, at, kind, text, detail)
            VALUES (NEW.id, NEW.last_change_at, 'severity', left(NEW.output, 10000),
                    jsonb_build_object('from', OLD.shown_severity, 'to', NEW.shown_severity));
        END IF;
        IF OLD.closed_at IS NULL AND NEW.closed_at IS NOT NULL THEN
            INSERT INTO problem_events (problem_id, at, kind, actor_id, actor, text)
            VALUES (NEW.id, NEW.closed_at, 'closed', NEW.closed_by_id, NEW.closed_by,
                    left(NEW.close_note, 10000));
        END IF;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER problems_log AFTER INSERT OR UPDATE ON problems
    FOR EACH ROW EXECUTE FUNCTION log_problem_event();

-- Everything worth showing at once is an event, so open pages hear of it
-- here (0025).
CREATE FUNCTION sentinel_live_problem() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('sentinel_live', host_id::text) FROM problems WHERE id = NEW.problem_id;
    RETURN NULL;
END $$;
CREATE TRIGGER problem_events_live AFTER INSERT ON problem_events
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_problem();

-- Notes people leave on a host or one of its services.
CREATE TABLE comments (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- NULL: about the host.
    service_id  BIGINT REFERENCES services (id) ON DELETE CASCADE,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    author_id   BIGINT,
    author      TEXT NOT NULL,
    text        TEXT NOT NULL CHECK (length(text) BETWEEN 1 AND 5000)
);
CREATE INDEX comments_host ON comments (host_id, id DESC);
CREATE INDEX comments_service ON comments (service_id) WHERE service_id IS NOT NULL;

-- May its problem be closed by hand? Off by default: a problem that is
-- still there should be acknowledged, not closed.
ALTER TABLE triggers ADD COLUMN manual_close BOOLEAN NOT NULL DEFAULT false;
-- Closed by hand while still true: no new problem until it was false once.
ALTER TABLE trigger_state ADD COLUMN dismissed BOOLEAN NOT NULL DEFAULT false;
