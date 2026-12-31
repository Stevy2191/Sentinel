-- Sentinel 2, migration 0270: at which site a host runs, by the switches that
-- have it, and what follows while that is not its own site. Developer notes:
-- v2/docs/dev/where-a-host-runs.md.

-- Since when a port has a host without a break. `mac_stays` cannot say it: who
-- comes back within a day has never left there.
CREATE TABLE host_sightings (
    host_id  BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    port_id  BIGINT NOT NULL REFERENCES interfaces (id) ON DELETE CASCADE,
    since    TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (host_id, port_id)
);
CREATE INDEX host_sightings_port ON host_sightings (port_id);

-- The sites a host ran at, one after the other.
CREATE TABLE host_stays (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id    BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    site_id    BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    -- Where it was seen last.
    switch_id  BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    port_id    BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    since      TIMESTAMPTZ NOT NULL,
    seen       TIMESTAMPTZ NOT NULL,
    -- NULL: it is there now.
    until      TIMESTAMPTZ,
    -- Not its own site, where it was before.
    away       BOOLEAN NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX host_stays_now ON host_stays (host_id) WHERE until IS NULL;
CREATE INDEX host_stays_host ON host_stays (host_id, since DESC);
CREATE INDEX host_stays_site ON host_stays (site_id);
CREATE INDEX host_stays_switch ON host_stays (switch_id) WHERE switch_id IS NOT NULL;
CREATE INDEX host_stays_port ON host_stays (port_id) WHERE port_id IS NOT NULL;
CREATE TRIGGER host_stays_live AFTER INSERT OR DELETE OR UPDATE OF away, until ON host_stays
    FOR EACH ROW EXECUTE FUNCTION sentinel_live_host();

-- Hosts that run at another site now.
CREATE VIEW hosts_away AS
    SELECT host_id, site_id, switch_id, port_id, since, seen FROM host_stays WHERE until IS NULL AND away;

-- Why nobody can say where a host runs, for those where that is so now.
CREATE TABLE host_unclear (
    host_id   BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    -- 'unread': behind a port that leads to a site whose switches do not have
    -- it. 'behind': behind another switch at a site. 'both': two sites have it.
    why       TEXT NOT NULL CHECK (why IN ('unread', 'behind', 'both')),
    site_id   BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    other_id  BIGINT REFERENCES folders (id) ON DELETE CASCADE
);
CREATE INDEX host_unclear_site ON host_unclear (site_id);
CREATE INDEX host_unclear_other ON host_unclear (other_id);

-- One problem for all that moved from one site to another. It needs a check:
-- that is on the first one that moved, and goes when all are back.
CREATE TABLE moved_groups (
    home_id     BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    site_id     BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    service_id  BIGINT UNIQUE REFERENCES services (id) ON DELETE SET NULL,
    PRIMARY KEY (home_id, site_id)
);
CREATE INDEX moved_groups_site ON moved_groups (site_id);

-- What such a problem is about, also when it is over.
CREATE TABLE moved_problems (
    problem_id  BIGINT PRIMARY KEY REFERENCES problems (id) ON DELETE CASCADE,
    home_id     BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    site_id     BIGINT REFERENCES folders (id) ON DELETE SET NULL
);
CREATE INDEX moved_problems_home ON moved_problems (home_id);
CREATE INDEX moved_problems_site ON moved_problems (site_id);
CREATE TABLE moved_hosts (
    problem_id  BIGINT NOT NULL REFERENCES moved_problems (problem_id) ON DELETE CASCADE,
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    switch_id   BIGINT REFERENCES hosts (id) ON DELETE SET NULL,
    port_id     BIGINT REFERENCES interfaces (id) ON DELETE SET NULL,
    since       TIMESTAMPTZ NOT NULL,
    -- When it was back, or not counted any more.
    until       TIMESTAMPTZ,
    PRIMARY KEY (problem_id, host_id)
);
CREATE INDEX moved_hosts_host ON moved_hosts (host_id);
CREATE INDEX moved_hosts_switch ON moved_hosts (switch_id) WHERE switch_id IS NOT NULL;
CREATE INDEX moved_hosts_port ON moved_hosts (port_id) WHERE port_id IS NOT NULL;

-- The new kind joins whatever kinds there are, as in 0240.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''moved''))', kinds);
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'problem_events'::regclass AND c.conname = 'problem_events_kind_check';
    ALTER TABLE problem_events DROP CONSTRAINT problem_events_kind_check;
    EXECUTE format('ALTER TABLE problem_events ADD CONSTRAINT problem_events_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''moved'', ''moved_back''))', kinds);
END $$;

-- What a host is reached through now. While it runs at another site that is the
-- switch there: what stands above it at home says nothing about it.
CREATE VIEW parents_now AS
    SELECT hp.host_id, hp.parent_id FROM host_parents hp
    WHERE NOT EXISTS (SELECT 1 FROM host_stays s WHERE s.host_id = hp.host_id AND s.until IS NULL AND s.away)
    UNION ALL
    SELECT a.host_id, a.switch_id FROM hosts_away a WHERE a.switch_id IS NOT NULL AND a.switch_id <> a.host_id;

-- As in 0033, by `parents_now`.
CREATE OR REPLACE VIEW host_parent_states AS
    SELECT hp.host_id, hp.parent_id, cs.state, cs.last_check
    FROM parents_now hp
    JOIN hosts p ON p.id = hp.parent_id AND p.state = 'enabled' AND p.check_mode <> 'none'
    JOIN check_status cs ON cs.host_id = p.id AND cs.service = '' AND cs.state <> 'PENDING';

-- Whether a host runs in a folder or below it: where it is now, or else its own.
CREATE FUNCTION runs_within(host BIGINT, folder BIGINT) RETURNS BOOLEAN LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    WITH RECURSIVE up (id) AS (
        SELECT coalesce((SELECT a.site_id FROM hosts_away a WHERE a.host_id = h.id), h.folder_id)
        FROM hosts h WHERE h.id = host
        UNION
        SELECT f.parent_id FROM up JOIN folders f ON f.id = up.id WHERE f.parent_id IS NOT NULL
    )
    SELECT EXISTS (SELECT 1 FROM up WHERE id = folder)
    );
END
$$;

-- As in 0121, by `runs_within`.
CREATE OR REPLACE FUNCTION site_cut_off(host bigint) RETURNS bigint LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    SELECT coalesce(g.root_id, g.problem_id) FROM redundancy_problems g
    WHERE g.state = 'all_down' AND g.problem_id IS NOT NULL AND g.cuts_off IS NOT NULL
      AND runs_within(host, g.cuts_off)
    ORDER BY g.problem_id LIMIT 1
    );
END
$$;

-- As in 0077, by `runs_within`.
CREATE OR REPLACE FUNCTION redundancy_awaited(host BIGINT, svc TEXT, since TIMESTAMPTZ) RETURNS SETOF BIGINT
LANGUAGE sql STABLE AS $$
    SELECT g.group_id FROM redundancy_problems g
    WHERE (g.pending OR g.read_at < since)
      AND (EXISTS (SELECT 1 FROM redundancy_checks c
                   WHERE c.group_id = g.group_id AND c.host_id = host AND c.service = svc)
           OR (svc = '' AND g.cuts_off IS NOT NULL AND runs_within(host, g.cuts_off)))
$$;

-- As in 0121, by `parents_now`.
CREATE OR REPLACE FUNCTION root_problem(host bigint) RETURNS bigint LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    WITH RECURSIVE up (id, depth) AS (
        SELECT host, 0
        UNION
        SELECT hp.parent_id, up.depth + 1
        FROM up JOIN parents_now hp ON hp.host_id = up.id
        WHERE up.depth < 32 AND host_cut_off(up.id)
    ), found AS (
        SELECT up.depth, coalesce(site_cut_off(up.id), CASE WHEN NOT host_cut_off(up.id) THEN
                   (SELECT p.id FROM problems p WHERE p.host_id = up.id AND p.service = '' AND p.trigger = ''
                                                  AND p.closed_at IS NULL) END) AS id
        FROM up
    )
    SELECT id FROM found WHERE id IS NOT NULL ORDER BY depth, id LIMIT 1
    );
END
$$;

-- As in 0033, by `parents_now`.
CREATE OR REPLACE FUNCTION hosts_cut_off_by(host BIGINT) RETURNS SETOF BIGINT LANGUAGE sql STABLE AS $$
    WITH RECURSIVE down (id) AS (
        SELECT hp.host_id FROM parents_now hp JOIN check_status cs ON cs.host_id = hp.host_id
        WHERE hp.parent_id = host AND cs.service = '' AND cs.state = 'UNREACHABLE'
        UNION
        SELECT hp.host_id FROM down JOIN parents_now hp ON hp.parent_id = down.id
        JOIN check_status cs ON cs.host_id = hp.host_id
        WHERE cs.service = '' AND cs.state = 'UNREACHABLE'
    )
    SELECT id FROM down
$$;

-- As in 0121. That servers moved has no cause, whatever becomes of the one that
-- carries the check.
CREATE OR REPLACE FUNCTION cause_of(host BIGINT, svc TEXT) RETURNS BIGINT LANGUAGE plpgsql STABLE AS $$
DECLARE
    grp   BIGINT;
    cause BIGINT;
    sid   BIGINT;
BEGIN
    IF is_moved_check(host, svc) THEN
        RETURN NULL;
    END IF;
    SELECT g.group_id INTO grp FROM redundancy_problems g WHERE g.host_id = host AND g.service = svc;
    IF grp IS NOT NULL THEN
        RETURN redundancy_cause(grp);
    END IF;
    SELECT coalesce(r.root_id, r.problem_id) INTO cause FROM redundancy_checks c
    JOIN redundancy_problems r ON r.group_id = c.group_id AND r.problem_id IS NOT NULL
    WHERE c.host_id = host AND c.service = svc AND c.state IN ('down', 'off')
      -- A device that is down explains more than a port on it.
      AND (svc = '' OR r.root_id IS NULL)
    ORDER BY r.problem_id LIMIT 1;
    IF cause IS NOT NULL THEN
        RETURN cause;
    END IF;
    cause := root_problem(host);
    IF cause IS NOT NULL OR svc = '' THEN
        RETURN cause;
    END IF;
    -- As in service_dependency_states.
    SELECT s.id INTO sid FROM services s WHERE s.host_id = host AND lower(s.name) = lower(svc) AND s.name = svc;
    RETURN (
        SELECT coalesce(p.root_id, p.id) FROM service_links d
        JOIN services a ON a.id = d.depends_on_id AND a.state = 'enabled'
        JOIN hosts h ON h.id = a.host_id AND h.state = 'enabled'
        JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.name AND cs.state = 'CRITICAL'
        JOIN problems p ON p.host_id = a.host_id AND p.service = a.name AND p.trigger = '' AND p.closed_at IS NULL
        WHERE d.service_id = sid
        ORDER BY p.id LIMIT 1);
END
$$;

CREATE FUNCTION is_moved_check(host BIGINT, svc TEXT) RETURNS BOOLEAN LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN svc <> '' AND EXISTS (SELECT 1 FROM moved_groups g JOIN services s ON s.id = g.service_id
                                 WHERE s.host_id = host AND s.name = svc);
END
$$;

-- As in 0260. That servers moved waits for nothing either.
CREATE OR REPLACE VIEW problems_held AS
    SELECT p.id, p.host_id, p.service, p.trigger, t.since,
           greatest(t.since, CASE WHEN p.trigger = '' THEN
                    to_timestamp((own.status->>'last_hard_change')::bigint) END) AS held_from,
           -- Its cause is over, and it was not checked since.
           (p.root_over_at IS NOT NULL AND p.trigger = ''
            AND coalesce(own.last_check < p.root_over_at, false))
           -- What it depends on: the parents of a host that is down, the host
           -- and the services of anything else. One parent known to be up is
           -- enough. A host without a check of its own says nothing, so its
           -- services wait for its parents instead.
           OR CASE WHEN p.trigger = '' AND (is_moved_check(p.host_id, p.service)
                       OR EXISTS (SELECT 1 FROM redundancy_problems g
                                  WHERE g.host_id = p.host_id AND g.service = p.service)) THEN
                  false
              WHEN p.service = '' AND p.trigger = '' THEN
                  (EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id)
                   AND NOT EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id
                                     AND s.state = 'UP' AND s.last_check >= t.since))
                  OR EXISTS (SELECT 1 FROM redundancy_awaited(p.host_id, '', t.since))
              ELSE
                  EXISTS (SELECT 1 FROM hosts h JOIN check_status hs ON hs.host_id = h.id AND hs.service = ''
                          WHERE h.id = p.host_id AND h.check_mode <> 'none' AND hs.state <> 'PENDING'
                            AND NOT (hs.state = 'UP' AND hs.last_check >= t.since))
                  OR (ph.check_mode = 'none'
                      AND EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id)
                      AND NOT EXISTS (SELECT 1 FROM host_parent_states s WHERE s.host_id = p.host_id
                                        AND s.state = 'UP' AND s.last_check >= t.since))
                  OR EXISTS (SELECT 1 FROM service_dependency_states s
                             WHERE s.host_id = p.host_id AND s.service = p.service
                               AND (s.state = 'CRITICAL' OR s.last_check < t.since))
                  OR (p.trigger = '' AND EXISTS (SELECT 1 FROM redundancy_awaited(p.host_id, p.service, t.since)))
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
