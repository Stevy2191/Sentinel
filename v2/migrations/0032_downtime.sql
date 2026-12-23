-- Sentinel 2, migration 0032: scheduled downtime (phase 2, C1).
--
-- downtimes and downtime_targets say what people planned; downtime_hosts is
-- what that comes down to, host by host, with the times it held for each.
-- The server keeps it up to date (crate::downtime) as hosts move and change
-- tags, so every question ("is this in downtime at that time?") is one
-- indexed lookup, and reports can later leave out exactly that time.
-- Developer notes: v2/docs/dev/downtime.md.

CREATE TABLE downtimes (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    starts_at   TIMESTAMPTZ NOT NULL,
    ends_at     TIMESTAMPTZ NOT NULL,
    reason      TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 500),
    -- People are snapshots, as in the audit log.
    author_id   BIGINT,
    author      TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Ended early, or canceled when that was before it began.
    ended_at    TIMESTAMPTZ,
    ended_by    TEXT,
    CHECK (ends_at > starts_at),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL))
);
CREATE INDEX downtimes_live ON downtimes (ends_at) WHERE ended_at IS NULL;

CREATE TABLE downtime_targets (
    downtime_id  BIGINT NOT NULL REFERENCES downtimes (id) ON DELETE CASCADE,
    position     INT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('host', 'service', 'folder', 'tag', 'host_group')),
    -- The host, service, folder (with everything below it), tag choice (for
    -- Site, the site's folder) or host group. No foreign key: a downtime of
    -- something deleted since stays as history, with the name it had.
    ref_id       BIGINT NOT NULL,
    tag_group_id BIGINT,
    name         TEXT NOT NULL,
    PRIMARY KEY (downtime_id, position),
    CHECK ((kind = 'tag') = (tag_group_id IS NOT NULL))
);

CREATE TABLE downtime_hosts (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    downtime_id  BIGINT NOT NULL REFERENCES downtimes (id) ON DELETE CASCADE,
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    -- '': the host with all its services; else only this service, by name as
    -- in problems.
    service      TEXT NOT NULL DEFAULT '',
    starts_at    TIMESTAMPTZ NOT NULL,
    ends_at      TIMESTAMPTZ NOT NULL,
    CHECK (ends_at >= starts_at)
);
CREATE INDEX downtime_hosts_host ON downtime_hosts (host_id, ends_at);
CREATE INDEX downtime_hosts_downtime ON downtime_hosts (downtime_id);

CREATE TRIGGER downtime_hosts_live AFTER INSERT OR UPDATE OR DELETE ON downtime_hosts
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();

-- The downtime a host (service '') or a service is in at a time, the one
-- that lasts longest; NULL when none.
CREATE FUNCTION downtime_at(host BIGINT, svc TEXT, at_time TIMESTAMPTZ) RETURNS BIGINT
LANGUAGE sql STABLE AS $$
    SELECT d.downtime_id FROM downtime_hosts d
    WHERE d.host_id = host AND d.service IN ('', svc)
      AND d.starts_at <= at_time AND d.ends_at > at_time
    ORDER BY d.ends_at DESC, d.id LIMIT 1
$$;

-- The downtime a problem opened in. The database fills it in, so no code
-- path can forget it.
ALTER TABLE problems ADD COLUMN downtime_id BIGINT REFERENCES downtimes (id) ON DELETE SET NULL;
CREATE INDEX problems_downtime ON problems (downtime_id) WHERE downtime_id IS NOT NULL;

CREATE FUNCTION mark_problem_downtime() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.downtime_id := downtime_at(NEW.host_id, NEW.service, NEW.opened_at);
    RETURN NEW;
END $$;
CREATE TRIGGER problems_downtime_mark BEFORE INSERT ON problems
    FOR EACH ROW EXECUTE FUNCTION mark_problem_downtime();

-- As in 0031, and the timeline says that it opened in downtime.
CREATE OR REPLACE FUNCTION log_problem_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO problem_events (problem_id, at, kind, text, detail)
        VALUES (NEW.id, NEW.opened_at, 'opened', left(NEW.output, 10000),
                jsonb_strip_nulls(jsonb_build_object('severity', NEW.severity, 'downtime', NEW.downtime_id)));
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
