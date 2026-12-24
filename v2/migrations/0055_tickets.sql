-- Sentinel 2, migration 0055: tickets at a service desk (phase 2, D13).
-- Zoho Desk is the first; nothing here is about Zoho alone. A ticket has a
-- table of its own, so that later ones can be about something else than a
-- problem. Developer notes: v2/docs/dev/ticketing.md.

CREATE TABLE ticket_desks (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind         TEXT NOT NULL UNIQUE CHECK (kind IN ('zoho')),
    enabled      BOOLEAN NOT NULL DEFAULT true,
    -- Routing and rules; the server checks them.
    settings     JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    -- What it signs in with, sealed for `desk:<kind>`. NULL: not connected.
    secrets      BYTEA,
    -- The desk could not be reached: nothing is sent until then.
    paused_until TIMESTAMPTZ,
    last_error   TEXT,
    last_error_at TIMESTAMPTZ,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE tickets (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    desk_id     BIGINT NOT NULL REFERENCES ticket_desks (id),
    -- What the desk calls it; NULL until it is open there.
    remote_id   TEXT,
    number      TEXT,
    url         TEXT,
    subject     TEXT NOT NULL DEFAULT '',
    department  TEXT,
    -- new: not open yet. gone: deleted or merged there. failed, canceled:
    -- never opened.
    state       TEXT NOT NULL DEFAULT 'new'
                CHECK (state IN ('new', 'open', 'on_hold', 'closed', 'gone', 'failed', 'canceled')),
    -- The desk's own word for it, and who has it.
    status      TEXT,
    assignee    TEXT,
    -- It is over, and the ticket waits for a person to say what fixed it.
    waits       BOOLEAN NOT NULL DEFAULT false,
    -- Since when an attempt to open it may have worked without an answer.
    tried_from  TIMESTAMPTZ,
    -- Comments the desk counted when they were last read.
    comments    BIGINT NOT NULL DEFAULT 0,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    checked_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at   TIMESTAMPTZ,
    UNIQUE (desk_id, remote_id)
);
CREATE INDEX tickets_check ON tickets (checked_at) WHERE state IN ('open', 'on_hold');

-- The problems a ticket is about: the same thing failing again soon after
-- goes on with the ticket.
CREATE TABLE ticket_problems (
    problem_id BIGINT PRIMARY KEY REFERENCES problems (id) ON DELETE CASCADE,
    ticket_id  BIGINT NOT NULL REFERENCES tickets (id) ON DELETE CASCADE
);
CREATE INDEX ticket_problems_ticket ON ticket_problems (ticket_id, problem_id);

-- Comments that came from the desk, so none comes twice.
CREATE TABLE ticket_comments (
    ticket_id BIGINT NOT NULL REFERENCES tickets (id) ON DELETE CASCADE,
    remote_id TEXT NOT NULL,
    PRIMARY KEY (ticket_id, remote_id)
);

-- What the desk still has to hear, one after the other for each ticket.
CREATE TABLE ticket_jobs (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    ticket_id   BIGINT NOT NULL REFERENCES tickets (id) ON DELETE CASCADE,
    -- open; again: the same thing failed again; event: something happened to
    -- the problem.
    kind        TEXT NOT NULL CHECK (kind IN ('open', 'again', 'event')),
    problem_id  BIGINT NOT NULL REFERENCES problems (id) ON DELETE CASCADE,
    event_id    BIGINT REFERENCES problem_events (id) ON DELETE CASCADE,
    attempts    INT NOT NULL DEFAULT 0,
    due_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    give_up_at  TIMESTAMPTZ NOT NULL DEFAULT now() + interval '1 day'
);
CREATE INDEX ticket_jobs_ticket ON ticket_jobs (ticket_id, id);

-- In the same transaction as the event. What came from the desk itself is
-- not sent back to it.
CREATE FUNCTION queue_ticket_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO ticket_jobs (ticket_id, kind, problem_id, event_id)
    SELECT t.id, 'event', NEW.problem_id, NEW.id
    FROM ticket_problems l
    JOIN tickets t ON t.id = l.ticket_id
    JOIN ticket_desks d ON d.id = t.desk_id
    WHERE l.problem_id = NEW.problem_id AND d.enabled AND d.secrets IS NOT NULL
      AND t.state IN ('new', 'open', 'on_hold', 'closed');
    RETURN NULL;
END $$;
CREATE TRIGGER problem_events_ticket AFTER INSERT ON problem_events
    FOR EACH ROW
    WHEN (NEW.kind IN ('severity', 'acknowledged', 'unacknowledged', 'comment', 'closed')
          AND NOT NEW.detail ? 'desk')
    EXECUTE FUNCTION queue_ticket_event();
