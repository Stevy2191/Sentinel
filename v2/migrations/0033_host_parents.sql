-- Sentinel 2, migration 0033: host parents (phase 2, C3), service
-- dependencies and hosts with alerts off (C4).
--
-- A host behind a switch cannot be reached when the switch is down. With
-- every parent down it is UNREACHABLE instead of DOWN, which is no problem
-- of its own, and problems on it point at the one that causes them, so one
-- outage is one alert. sentinel_store::telling asks these functions and
-- decides who is told. Developer notes: v2/docs/dev/one-outage-one-alert.md.

CREATE TABLE host_parents (
    host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    parent_id  BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    PRIMARY KEY (host_id, parent_id),
    -- Longer loops are refused by the server, under a lock.
    CHECK (host_id <> parent_id)
);
CREATE INDEX host_parents_parent ON host_parents (parent_id);
CREATE TRIGGER host_parents_live AFTER INSERT OR DELETE ON host_parents
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();

-- The parents that say something: checked, and with a result.
CREATE VIEW host_parent_states AS
    SELECT hp.host_id, hp.parent_id, cs.state, cs.last_check
    FROM host_parents hp
    JOIN hosts p ON p.id = hp.parent_id AND p.state = 'enabled' AND p.check_mode <> 'none'
    JOIN check_status cs ON cs.host_id = p.id AND cs.service = '' AND cs.state <> 'PENDING';

-- "When A is CRITICAL, do not alert for B": the service, and what it depends
-- on. Loops are refused by the server, under a lock.
CREATE TABLE service_dependencies (
    service_id     BIGINT NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    depends_on_id  BIGINT NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    PRIMARY KEY (service_id, depends_on_id),
    CHECK (service_id <> depends_on_id)
);
CREATE INDEX service_dependencies_on ON service_dependencies (depends_on_id);

-- Off: checked and counted as always, but nobody is told.
ALTER TABLE hosts ADD COLUMN alerts BOOLEAN NOT NULL DEFAULT true;

ALTER TABLE problems
    -- The problem that causes this one; nobody is told about a symptom.
    ADD COLUMN root_id BIGINT REFERENCES problems (id) ON DELETE SET NULL,
    -- When the cause was over: this one counts again once a newer check
    -- says it is still there.
    ADD COLUMN root_over_at TIMESTAMPTZ;
CREATE INDEX problems_root ON problems (root_id) WHERE root_id IS NOT NULL;

-- What services depend on, where that is checked and has a result; by host
-- and name, as problems have it.
CREATE VIEW service_dependency_states AS
    SELECT s.host_id, s.name AS service, a.host_id AS on_host_id, a.name AS on_service, cs.state, cs.last_check
    FROM service_dependencies d
    JOIN services s ON s.id = d.service_id
    JOIN services a ON a.id = d.depends_on_id AND a.state = 'enabled'
    JOIN hosts h ON h.id = a.host_id AND h.state = 'enabled'
    JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.name AND cs.state <> 'PENDING';

-- Whether a host is cut off: every parent that says something is DOWN or
-- UNREACHABLE itself. False without parents.
CREATE FUNCTION host_cut_off(host BIGINT) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT coalesce(bool_and(s.state IN ('DOWN', 'UNREACHABLE')), false)
    FROM host_parent_states s WHERE s.host_id = host
$$;

-- The open problem that explains why a host cannot be reached: its own
-- when it is DOWN, else that of the nearest host above it that is.
CREATE FUNCTION root_problem(host BIGINT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    WITH RECURSIVE up (id, depth) AS (
        SELECT host, 0
        UNION
        SELECT hp.parent_id, up.depth + 1
        FROM up JOIN host_parents hp ON hp.host_id = up.id
        WHERE up.depth < 32 AND host_cut_off(up.id)
    )
    SELECT p.id FROM up
    JOIN problems p ON p.host_id = up.id AND p.service = '' AND p.trigger = '' AND p.closed_at IS NULL
    WHERE NOT host_cut_off(up.id)
    ORDER BY up.depth, p.id LIMIT 1
$$;

-- The open problem that causes one about this host and service: that of the
-- host, or of a CRITICAL service it depends on (or what causes that one).
CREATE FUNCTION cause_of(host BIGINT, svc TEXT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    SELECT coalesce(root_problem(host), (
        SELECT coalesce(p.root_id, p.id) FROM service_dependency_states s
        JOIN problems p ON p.host_id = s.on_host_id AND p.service = s.on_service AND p.trigger = ''
                       AND p.closed_at IS NULL
        WHERE s.host_id = host AND s.service = svc AND s.state = 'CRITICAL'
        ORDER BY p.id LIMIT 1))
$$;

-- The hosts below a host that are UNREACHABLE because of it.
CREATE FUNCTION hosts_cut_off_by(host BIGINT) RETURNS SETOF BIGINT LANGUAGE sql STABLE AS $$
    WITH RECURSIVE down (id) AS (
        SELECT hp.host_id FROM host_parents hp JOIN check_status cs ON cs.host_id = hp.host_id
        WHERE hp.parent_id = host AND cs.service = '' AND cs.state = 'UNREACHABLE'
        UNION
        SELECT hp.host_id FROM down JOIN host_parents hp ON hp.parent_id = down.id
        JOIN check_status cs ON cs.host_id = hp.host_id
        WHERE cs.service = '' AND cs.state = 'UNREACHABLE'
    )
    SELECT id FROM down
$$;

ALTER TABLE problem_events DROP CONSTRAINT problem_events_kind_check;
ALTER TABLE problem_events ADD CONSTRAINT problem_events_kind_check
    CHECK (kind IS NOT NULL AND kind IN
        ('opened', 'severity', 'closed', 'acknowledged', 'unacknowledged', 'comment',
         'suppressed', 'unsuppressed', 'ticket', 'symptom', 'cause_over'));

-- The timeline says what causes the problem.
CREATE FUNCTION log_problem_root() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO problem_events (problem_id, kind, detail)
    SELECT NEW.id, CASE WHEN NEW.root_id IS NULL THEN 'cause_over' ELSE 'symptom' END,
           coalesce((SELECT jsonb_build_object('problem', r.id, 'host', h.name)
                     FROM problems r JOIN hosts h ON h.id = r.host_id
                     WHERE r.id = coalesce(NEW.root_id, OLD.root_id)), '{}');
    RETURN NULL;
END $$;
CREATE TRIGGER problems_log_root AFTER UPDATE OF root_id ON problems
    FOR EACH ROW WHEN (OLD.root_id IS DISTINCT FROM NEW.root_id AND NEW.closed_at IS NULL)
    EXECUTE FUNCTION log_problem_root();

-- Open problems people have not heard the latest of, that are no symptoms,
-- do not flap and are on a host with alerts. `waits`: a check that would tell more is due first, seen
-- from `since`; `held_from` is when it could have been told.
CREATE VIEW problems_held AS
    SELECT p.id, p.host_id, p.service, p.trigger, t.since,
           greatest(t.since, CASE WHEN p.trigger = '' THEN
                    to_timestamp((own.status->>'last_hard_change')::bigint) END) AS held_from,
           -- Its cause is over, and it was not checked since.
           (p.root_over_at IS NOT NULL AND p.trigger = ''
            AND coalesce(own.last_check < p.root_over_at, false))
           -- What it depends on: the parents of a host that is down, the host
           -- and the services of anything else. One parent known to be up is
           -- enough.
           OR CASE WHEN p.service = '' AND p.trigger = '' THEN
                  EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id)
                  AND NOT EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id
                                    AND s.state = 'UP' AND s.last_check >= t.since)
              ELSE
                  EXISTS (SELECT 1 FROM hosts h JOIN check_status hs ON hs.host_id = h.id AND hs.service = ''
                          WHERE h.id = p.host_id AND h.check_mode <> 'none' AND hs.state <> 'PENDING'
                            AND NOT (hs.state = 'UP' AND hs.last_check >= t.since))
                  OR EXISTS (SELECT 1 FROM service_dependency_states s
                             WHERE s.host_id = p.host_id AND s.service = p.service
                               AND (s.state = 'CRITICAL' OR s.last_check < t.since))
              END AS waits
    FROM problems p
    JOIN hosts ph ON ph.id = p.host_id AND ph.alerts
    LEFT JOIN check_status own ON own.host_id = p.host_id AND own.service = p.service
    CROSS JOIN LATERAL (
        SELECT greatest(p.root_over_at,
                        CASE WHEN p.trigger = '' THEN to_timestamp((own.status->>'last_change')::bigint) END,
                        CASE WHEN p.trigger <> '' THEN p.opened_at END) AS since
    ) t
    WHERE p.closed_at IS NULL AND p.held AND p.root_id IS NULL
      AND NOT (p.trigger = '' AND coalesce((own.status->>'flapping')::bool, false));
