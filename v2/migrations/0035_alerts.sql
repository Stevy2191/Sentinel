-- Sentinel 2, migration 0035: alerts (phase 2, D1, D3, D4 and D5): how
-- people are reached, which problems they are told about, and every message
-- sent. Developer notes: v2/docs/dev/alerts.md.

CREATE FUNCTION severity_rank(severity TEXT) RETURNS INT LANGUAGE sql IMMUTABLE AS $$
    SELECT array_position(ARRAY['information', 'warning', 'average', 'high', 'disaster'], severity)
$$;

-- Ways to reach people. What a kind needs is in the server (crate::alerts).
CREATE TABLE alert_channels (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    built_in   TEXT UNIQUE,
    kind       TEXT NOT NULL,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    enabled    BOOLEAN NOT NULL DEFAULT true,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX alert_channels_name ON alert_channels (lower(name));
INSERT INTO alert_channels (built_in, kind, name) VALUES ('email', 'email', 'Email');

-- How one person wants to be reached, and for what.
CREATE TABLE user_media (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id        BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    channel_id     BIGINT NOT NULL REFERENCES alert_channels (id) ON DELETE CASCADE,
    -- NULL (email only): the account's own address, whatever it is then.
    address        TEXT CHECK (length(address) BETWEEN 1 AND 254),
    min_severity   TEXT NOT NULL DEFAULT 'warning' CHECK (severity_rank(min_severity) IS NOT NULL),
    time_period_id BIGINT NOT NULL REFERENCES time_periods (id) ON DELETE RESTRICT,
    enabled        BOOLEAN NOT NULL DEFAULT true,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX user_media_user ON user_media (user_id);
CREATE INDEX user_media_period ON user_media (time_period_id);

-- Everyone starts with email to the address of their account.
CREATE FUNCTION users_default_media() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO user_media (user_id, channel_id, time_period_id)
    SELECT NEW.id, c.id, t.id FROM alert_channels c, time_periods t
    WHERE c.built_in = 'email' AND t.built_in = 'always';
    RETURN NULL;
END $$;
CREATE TRIGGER users_default_media AFTER INSERT ON users
    FOR EACH ROW EXECUTE FUNCTION users_default_media();
INSERT INTO user_media (user_id, channel_id, time_period_id)
    SELECT u.id, c.id, t.id FROM users u, alert_channels c, time_periods t
    WHERE c.built_in = 'email' AND t.built_in = 'always';

-- Who is told what, when, and what happens if nobody responds.
CREATE TABLE alert_actions (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    built_in     TEXT UNIQUE,
    name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    enabled      BOOLEAN NOT NULL DEFAULT true,
    -- [{"kind": "severity", "at_least": "high"}, ...]: which problems.
    conditions   JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(conditions) = 'array'),
    -- all, any, or a formula over their letters: "A and (B or C)".
    combine      TEXT NOT NULL DEFAULT 'all',
    -- [{"kind": "send", "after_minutes": 0, "to": [{"kind": "everyone"}],
    --   "channel_ids": [], "repeat_minutes": 30, "repeat_times": null,
    --   "when_acknowledged": false}]
    steps        JSONB NOT NULL CHECK (jsonb_typeof(steps) = 'array'),
    -- Tell those who were told that it is over.
    recovery     BOOLEAN NOT NULL DEFAULT true,
    -- What else they hear of: acknowledged, worse, comment.
    updates      TEXT[] NOT NULL DEFAULT '{acknowledged,worse}'
                 CHECK (updates <@ '{acknowledged,worse,comment}'::text[]),
    -- Only problems that people were due to hear of since then.
    active_since TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX alert_actions_name ON alert_actions (lower(name));
INSERT INTO alert_actions (built_in, name, conditions, steps) VALUES
    ('tell_the_team', 'Tell the team',
     '[{"kind": "severity", "at_least": "high"}]',
     '[{"kind": "send", "after_minutes": 0, "to": [{"kind": "everyone"}], "channel_ids": [],
        "repeat_minutes": 30, "repeat_times": null, "when_acknowledged": false}]');

-- Since when people should hear of a problem: when it is announced, and
-- again when it gets worse. NULL for those from before this version.
ALTER TABLE problems ADD COLUMN alert_from TIMESTAMPTZ;
CREATE FUNCTION mark_problem_alert() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.announced AND (TG_OP = 'INSERT' OR NOT OLD.announced
        -- shown_severity is generated after this runs.
        OR severity_rank(coalesce(NEW.own_severity, NEW.severity)) > severity_rank(OLD.shown_severity))
    THEN
        NEW.alert_from := now();
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER problems_mark_alert BEFORE INSERT OR UPDATE OF announced, severity, own_severity ON problems
    FOR EACH ROW EXECUTE FUNCTION mark_problem_alert();
CREATE INDEX problems_alert ON problems (alert_from) WHERE alert_from IS NOT NULL AND closed_at IS NULL;

-- An action at work on a problem, and when each of its steps is due.
CREATE TABLE alert_escalations (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    problem_id BIGINT NOT NULL REFERENCES problems (id) ON DELETE CASCADE,
    action_id  BIGINT NOT NULL REFERENCES alert_actions (id) ON DELETE CASCADE,
    started_at TIMESTAMPTZ NOT NULL,
    -- The problem closed and those who were told know it.
    ended_at   TIMESTAMPTZ,
    UNIQUE (problem_id, action_id)
);
CREATE INDEX alert_escalations_action ON alert_escalations (action_id);
CREATE INDEX alert_escalations_live ON alert_escalations (problem_id) WHERE ended_at IS NULL;

CREATE TABLE alert_steps (
    escalation_id     BIGINT NOT NULL REFERENCES alert_escalations (id) ON DELETE CASCADE,
    -- Its place in the action's steps, from 0.
    step              INT NOT NULL,
    -- NULL: done.
    due_at            TIMESTAMPTZ,
    done_times        INT NOT NULL DEFAULT 0,
    when_acknowledged BOOLEAN NOT NULL,
    PRIMARY KEY (escalation_id, step)
);
CREATE INDEX alert_steps_due ON alert_steps (due_at) WHERE due_at IS NOT NULL;

-- Things that happened to a problem that people may still have to hear of.
CREATE TABLE alert_updates (
    event_id   BIGINT PRIMARY KEY REFERENCES problem_events (id) ON DELETE CASCADE,
    problem_id BIGINT NOT NULL REFERENCES problems (id) ON DELETE CASCADE
);
CREATE INDEX alert_updates_problem ON alert_updates (problem_id);
CREATE FUNCTION queue_alert_update() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO alert_updates (event_id, problem_id)
    SELECT NEW.id, NEW.problem_id
    WHERE EXISTS (SELECT 1 FROM alert_escalations e
                  WHERE e.problem_id = NEW.problem_id AND e.ended_at IS NULL);
    RETURN NULL;
END $$;
CREATE TRIGGER problem_events_alert AFTER INSERT ON problem_events
    FOR EACH ROW WHEN (NEW.kind IN ('acknowledged', 'severity', 'comment'))
    EXECUTE FUNCTION queue_alert_update();

ALTER TABLE problem_events DROP CONSTRAINT problem_events_kind_check;
ALTER TABLE problem_events ADD CONSTRAINT problem_events_kind_check
    CHECK (kind IS NOT NULL AND kind IN
        ('opened', 'severity', 'closed', 'acknowledged', 'unacknowledged', 'comment',
         'suppressed', 'unsuppressed', 'ticket', 'symptom', 'cause_over', 'alert', 'alert_failed'));

-- Why nobody is to be told of an open problem for now; NULL when nothing
-- speaks against it. The same reasons as in problems_held, for problems
-- that were announced before.
CREATE FUNCTION alert_pause(p problems, at_time TIMESTAMPTZ) RETURNS TEXT LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN NOT p.announced THEN 'held'
        WHEN downtime_at(p.host_id, p.service, at_time) IS NOT NULL THEN 'downtime'
        WHEN NOT (SELECT h.alerts FROM hosts h WHERE h.id = p.host_id) THEN 'alerts_off'
        WHEN p.root_id IS NOT NULL THEN 'symptom'
        WHEN p.suppressed_until > at_time THEN 'suppressed'
        WHEN p.trigger = '' AND EXISTS (
            SELECT 1 FROM check_status c WHERE c.host_id = p.host_id AND c.service = p.service
              AND coalesce((c.status ->> 'flapping')::boolean, false)) THEN 'flapping'
        -- Its cause is over: it counts again after a newer check, at the
        -- latest after 5 minutes.
        WHEN p.root_over_at IS NOT NULL AND p.trigger = ''
             AND at_time < p.root_over_at + interval '5 minutes' AND EXISTS (
            SELECT 1 FROM check_status c WHERE c.host_id = p.host_id AND c.service = p.service
              AND c.last_check < p.root_over_at) THEN 'waiting'
        WHEN p.acked_at IS NOT NULL AND p.ack_stops_escalation THEN 'acknowledged'
    END
$$;

-- The outbox and the delivery log in one: every message, to one address.
-- Names are copies, and problem, host and person have no foreign key that
-- would take the row along: who was told must outlive them. A message needs
-- no problem (tests, reports).
CREATE TABLE notifications (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- problem, repeat, recovery, update or test.
    kind         TEXT NOT NULL,
    problem_id   BIGINT,
    problem      TEXT NOT NULL DEFAULT '',
    severity     TEXT,
    host_id      BIGINT,
    host         TEXT NOT NULL DEFAULT '',
    folder_id    BIGINT,
    action_id    BIGINT,
    action       TEXT NOT NULL DEFAULT '',
    step         INT,
    user_id      BIGINT,
    recipient    TEXT NOT NULL,
    media_id     BIGINT,
    channel_id   BIGINT,
    channel_kind TEXT NOT NULL,
    channel      TEXT NOT NULL,
    address      TEXT NOT NULL,
    subject      TEXT NOT NULL,
    body         TEXT NOT NULL,
    state        TEXT NOT NULL DEFAULT 'queued'
                 CHECK (state IN ('queued', 'sending', 'sent', 'failed', 'canceled')),
    attempts     INT NOT NULL DEFAULT 0,
    -- When to try (again); while sending, when to give up on whoever does.
    due_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at  TIMESTAMPTZ
);
CREATE INDEX notifications_due ON notifications (due_at) WHERE state IN ('queued', 'sending');
CREATE INDEX notifications_problem ON notifications (problem_id) WHERE problem_id IS NOT NULL;
CREATE INDEX notifications_created ON notifications (created_at);

CREATE TABLE delivery_attempts (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    notification_id BIGINT NOT NULL REFERENCES notifications (id) ON DELETE CASCADE,
    at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    ok              BOOLEAN NOT NULL,
    -- What the other side said, or what went wrong.
    answer          TEXT NOT NULL,
    took_ms         INT NOT NULL
);
CREATE INDEX delivery_attempts_notification ON delivery_attempts (notification_id);
