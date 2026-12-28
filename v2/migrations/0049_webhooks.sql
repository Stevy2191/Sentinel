-- Sentinel 2, migration 0049: webhooks out (phase 2, D11): what happens to
-- problems and to the configuration, sent to other systems as signed JSON.
-- Not alerts: no conditions, no escalation, no person; a webhook gets every
-- event it asked for. Developer notes: v2/docs/dev/webhooks.md.

CREATE TABLE webhooks (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name         TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    enabled      BOOLEAN NOT NULL DEFAULT true,
    -- problem.opened, change.updated, ...: the server knows them all.
    events       TEXT[] NOT NULL CHECK (cardinality(events) > 0),
    -- For events of problems.
    min_severity TEXT NOT NULL DEFAULT 'information' CHECK (severity_rank(min_severity) IS NOT NULL),
    -- {"url", "headers", "key"}, sealed for `webhook:<id>`.
    secrets      BYTEA,
    -- The other side could not be reached: nothing is sent until then.
    paused_until TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX webhooks_name ON webhooks (lower(name));

-- The outbox and the log in one.
CREATE TABLE webhook_deliveries (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    webhook_id  BIGINT NOT NULL REFERENCES webhooks (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    event       TEXT NOT NULL,
    -- The row in problem_events or config_changes; NULL for a test. No
    -- foreign key: the log outlives it.
    source_id   BIGINT,
    problem_id  BIGINT,
    -- Written before the first try, so every try sends the same.
    body        TEXT,
    state       TEXT NOT NULL DEFAULT 'queued'
                CHECK (state IN ('queued', 'sending', 'sent', 'failed', 'canceled')),
    attempts    INT NOT NULL DEFAULT 0,
    -- When to try (again); while sending, when to give up on whoever does.
    due_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    give_up_at  TIMESTAMPTZ NOT NULL DEFAULT now() + interval '1 day',
    finished_at TIMESTAMPTZ,
    -- What came of the last try.
    status      INT,
    answer      TEXT
);
CREATE INDEX webhook_deliveries_due ON webhook_deliveries (webhook_id, id) WHERE state IN ('queued', 'sending');
CREATE INDEX webhook_deliveries_log ON webhook_deliveries (webhook_id, id DESC);
CREATE INDEX webhook_deliveries_problem ON webhook_deliveries (problem_id, webhook_id) WHERE problem_id IS NOT NULL;
CREATE INDEX webhook_deliveries_created ON webhook_deliveries (created_at);

-- In the same transaction as the event, so none is lost and none is sent
-- that did not happen.
CREATE FUNCTION queue_problem_webhook() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO webhook_deliveries (webhook_id, event, source_id, problem_id)
    SELECT w.id, 'problem.' || NEW.kind, NEW.id, NEW.problem_id
    FROM webhooks w JOIN problems p ON p.id = NEW.problem_id
    WHERE w.enabled AND 'problem.' || NEW.kind = ANY (w.events)
      AND (severity_rank(p.shown_severity) >= severity_rank(w.min_severity)
           -- One it heard of before: also that it is less severe now, or over.
           OR EXISTS (SELECT 1 FROM webhook_deliveries d
                      WHERE d.webhook_id = w.id AND d.problem_id = NEW.problem_id));
    RETURN NULL;
END $$;
CREATE TRIGGER problem_events_webhook AFTER INSERT ON problem_events
    FOR EACH ROW EXECUTE FUNCTION queue_problem_webhook();

CREATE FUNCTION queue_change_webhook() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO webhook_deliveries (webhook_id, event, source_id)
    SELECT w.id, 'change.' || NEW.action || 'd', NEW.id
    FROM webhooks w
    WHERE w.enabled AND 'change.' || NEW.action || 'd' = ANY (w.events);
    RETURN NULL;
END $$;
CREATE TRIGGER config_changes_webhook AFTER INSERT ON config_changes
    FOR EACH ROW EXECUTE FUNCTION queue_change_webhook();
