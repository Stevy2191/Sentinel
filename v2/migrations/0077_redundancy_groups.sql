-- Sentinel 2, migration 0077: what backs each other up, and sites that are
-- cut off (phase 3, F2). Developer notes: v2/docs/dev/redundancy.md.

-- 'date' belongs to migration 0082, which may be there already.
ALTER TABLE services DROP CONSTRAINT services_kind_check;
ALTER TABLE services ADD CONSTRAINT services_kind_check
    CHECK (kind IS NOT NULL AND kind IN
        ('icmp', 'tcp', 'http', 'tls', 'dns', 'domain', 'push', 'self', 'date', 'snmp', 'group'));

CREATE TABLE redundancy_groups (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The site whose page shows it.
    folder_id     BIGINT NOT NULL REFERENCES folders (id) ON DELETE CASCADE,
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- NULL: nobody is told.
    one_down      TEXT CHECK (one_down IN ('information', 'warning', 'average', 'high', 'disaster')),
    on_backup     TEXT CHECK (on_backup IN ('information', 'warning', 'average', 'high', 'disaster')),
    all_down      TEXT NOT NULL CHECK (all_down IN ('information', 'warning', 'average', 'high', 'disaster')),
    -- The site that cannot be reached when all are down.
    cuts_off      BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    -- Its check, on the device of its first member. It carries the problem.
    -- NULL when that host was deleted; the server then adds it to another.
    service_id    BIGINT UNIQUE REFERENCES services (id) ON DELETE SET NULL,

    -- How it is, kept by the server. The last that was known while the
    -- devices do not answer (`known` is false then).
    state         TEXT NOT NULL DEFAULT 'ok'
                  CHECK (state IS NOT NULL AND state IN ('ok', 'one_down', 'on_backup', 'all_down')),
    known         BOOLEAN NOT NULL DEFAULT false,
    since         TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Its problem opens within a minute, unless this passes.
    pending       BOOLEAN NOT NULL DEFAULT false,
    -- Every device of it was asked since then.
    read_at       TIMESTAMPTZ
);
CREATE UNIQUE INDEX redundancy_groups_name ON redundancy_groups (folder_id, lower(name));
CREATE INDEX redundancy_groups_cuts_off ON redundancy_groups (cuts_off) WHERE cuts_off IS NOT NULL;

CREATE TABLE redundancy_members (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    group_id      BIGINT NOT NULL REFERENCES redundancy_groups (id) ON DELETE CASCADE,
    place         INTEGER NOT NULL,
    used_for      TEXT NOT NULL CHECK (used_for IS NOT NULL AND used_for IN ('primary', 'backup')),
    circuit_id    BIGINT REFERENCES circuits (id) ON DELETE CASCADE,
    interface_id  BIGINT REFERENCES interfaces (id) ON DELETE CASCADE,
    host_id       BIGINT REFERENCES hosts (id) ON DELETE CASCADE,
    -- As the server saw it last.
    state         TEXT NOT NULL DEFAULT 'unknown'
                  CHECK (state IS NOT NULL AND state IN ('up', 'down', 'off', 'unknown')),
    CHECK (num_nonnulls(circuit_id, interface_id, host_id) = 1),
    UNIQUE (group_id, circuit_id),
    UNIQUE (group_id, interface_id),
    UNIQUE (group_id, host_id)
);
CREATE INDEX redundancy_members_circuit ON redundancy_members (circuit_id) WHERE circuit_id IS NOT NULL;
CREATE INDEX redundancy_members_interface ON redundancy_members (interface_id) WHERE interface_id IS NOT NULL;
CREATE INDEX redundancy_members_host ON redundancy_members (host_id) WHERE host_id IS NOT NULL;

-- Members with the port each is on, and the device that is asked about it.
CREATE VIEW redundancy_parts AS
    SELECT m.id, m.group_id, m.state, m.host_id IS NOT NULL AS is_host,
           coalesce(m.interface_id, c.interface_id) AS interface_id,
           coalesce(m.host_id, i.host_id) AS device_id
    FROM redundancy_members m
    LEFT JOIN circuits c ON c.id = m.circuit_id
    LEFT JOIN interfaces i ON i.id = coalesce(m.interface_id, c.interface_id);

-- The groups whose check runs, with their open problem.
CREATE VIEW redundancy_problems AS
    SELECT g.id AS group_id, g.state, g.cuts_off, g.pending, g.read_at, s.host_id, s.name AS service,
           p.id AS problem_id, p.root_id
    FROM redundancy_groups g
    JOIN services s ON s.id = g.service_id AND s.state = 'enabled'
    JOIN hosts h ON h.id = s.host_id AND h.state = 'enabled'
    LEFT JOIN problems p ON p.host_id = s.host_id AND p.service = s.name AND p.trigger = '' AND p.closed_at IS NULL;

-- Whether a host is in a folder or below it.
CREATE FUNCTION host_within(host BIGINT, folder BIGINT) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    WITH RECURSIVE up (id) AS (
        SELECT folder_id FROM hosts WHERE id = host
        UNION
        SELECT f.parent_id FROM up JOIN folders f ON f.id = up.id WHERE f.parent_id IS NOT NULL
    )
    SELECT EXISTS (SELECT 1 FROM up WHERE id = folder)
$$;

-- The open problem of the group that cuts off the site of a host. Only a
-- problem counts, so nothing is ever quiet without one.
CREATE FUNCTION site_cut_off(host BIGINT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    SELECT coalesce(g.root_id, g.problem_id) FROM redundancy_problems g
    WHERE g.state = 'all_down' AND g.problem_id IS NOT NULL AND g.cuts_off IS NOT NULL
      AND host_within(host, g.cuts_off)
    ORDER BY g.problem_id LIMIT 1
$$;

-- As in 0033, and a host whose site is cut off.
CREATE OR REPLACE FUNCTION host_cut_off(host BIGINT) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT coalesce(bool_and(s.state IN ('DOWN', 'UNREACHABLE')), false) OR site_cut_off(host) IS NOT NULL
    FROM host_parent_states s WHERE s.host_id = host
$$;

CREATE OR REPLACE FUNCTION root_problem(host BIGINT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    WITH RECURSIVE up (id, depth) AS (
        SELECT host, 0
        UNION
        SELECT hp.parent_id, up.depth + 1
        FROM up JOIN host_parents hp ON hp.host_id = up.id
        WHERE up.depth < 32 AND host_cut_off(up.id)
    ), found AS (
        SELECT up.depth, coalesce(site_cut_off(up.id), CASE WHEN NOT host_cut_off(up.id) THEN
                   (SELECT p.id FROM problems p WHERE p.host_id = up.id AND p.service = '' AND p.trigger = ''
                                                  AND p.closed_at IS NULL) END) AS id
        FROM up
    )
    SELECT id FROM found WHERE id IS NOT NULL ORDER BY depth, id LIMIT 1
$$;

-- What causes the problem of a group: a device that is down and has every
-- port of it that is down. Not one of the site that is cut off, which is down
-- because of it, and none when a host is a member, whose problem is the
-- symptom. Of two groups that cut each other off, the first is the cause.
CREATE FUNCTION redundancy_cause(grp BIGINT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    SELECT min(c.id) FROM redundancy_problems g
    CROSS JOIN LATERAL (
        SELECT CASE WHEN host_within(m.device_id, g.cuts_off) THEN NULL ELSE root_problem(m.device_id) END AS id
        FROM redundancy_parts m JOIN check_status cs ON cs.host_id = m.device_id AND cs.service = ''
        WHERE m.group_id = grp AND m.state = 'down' AND cs.state IN ('DOWN', 'UNREACHABLE')
    ) c
    WHERE g.group_id = grp
      AND NOT EXISTS (SELECT 1 FROM redundancy_parts m WHERE m.group_id = grp AND m.is_host)
      AND NOT EXISTS (SELECT 1 FROM redundancy_parts m
                      LEFT JOIN check_status cs ON cs.host_id = m.device_id AND cs.service = ''
                      WHERE m.group_id = grp AND m.state = 'down'
                        AND coalesce(cs.state, '') NOT IN ('DOWN', 'UNREACHABLE'))
    HAVING count(*) = count(c.id)
       AND NOT EXISTS (SELECT 1 FROM redundancy_problems o
                       WHERE o.problem_id = min(c.id) AND o.problem_id > max(g.problem_id))
$$;

-- The groups that a check is about: that of a member's port, or of a member
-- that is a host.
CREATE VIEW redundancy_checks AS
    SELECT m.group_id, s.host_id, s.name AS service, m.state
    FROM redundancy_parts m
    JOIN services s ON s.host_id = m.device_id AND s.kind = 'snmp' AND s.params ->> 'part' = 'port'
                   AND s.params ->> 'instance' = m.interface_id::TEXT
    UNION ALL
    SELECT m.group_id, m.device_id, '', m.state FROM redundancy_parts m WHERE m.is_host;

-- As in 0033. A group's own problem has only a device as its cause, and that
-- of a member that is down is a symptom of the group's.
CREATE OR REPLACE FUNCTION cause_of(host BIGINT, svc TEXT) RETURNS BIGINT LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN g.group_id IS NOT NULL THEN redundancy_cause(g.group_id) ELSE coalesce(
        (SELECT coalesce(r.root_id, r.problem_id) FROM redundancy_checks c
         JOIN redundancy_problems r ON r.group_id = c.group_id AND r.problem_id IS NOT NULL
         WHERE c.host_id = host AND c.service = svc AND c.state IN ('down', 'off')
           -- A device that is down explains more than a port on it.
           AND (svc = '' OR r.root_id IS NULL)
         ORDER BY r.problem_id LIMIT 1),
        root_problem(host),
        (SELECT coalesce(p.root_id, p.id) FROM service_dependency_states s
         JOIN problems p ON p.host_id = s.on_host_id AND p.service = s.on_service AND p.trigger = ''
                        AND p.closed_at IS NULL
         WHERE s.host_id = host AND s.service = svc AND s.state = 'CRITICAL'
         ORDER BY p.id LIMIT 1)) END
    FROM (SELECT 1) one
    LEFT JOIN redundancy_problems g ON g.host_id = host AND g.service = svc
$$;

-- The groups that could explain a problem of this host and service, and were
-- not looked at since then: their devices are to be asked first.
CREATE FUNCTION redundancy_awaited(host BIGINT, svc TEXT, since TIMESTAMPTZ) RETURNS SETOF BIGINT
LANGUAGE sql STABLE AS $$
    SELECT g.group_id FROM redundancy_problems g
    WHERE (g.pending OR g.read_at < since)
      AND (EXISTS (SELECT 1 FROM redundancy_checks c
                   WHERE c.group_id = g.group_id AND c.host_id = host AND c.service = svc)
           OR (svc = '' AND g.cuts_off IS NOT NULL AND host_within(host, g.cuts_off)))
$$;

-- As in 0033, and problems that a group could explain wait for it. That of a
-- group waits for nothing: it is made from what was asked already.
CREATE OR REPLACE VIEW problems_held AS
    SELECT p.id, p.host_id, p.service, p.trigger, t.since,
           greatest(t.since, CASE WHEN p.trigger = '' THEN
                    to_timestamp((own.status->>'last_hard_change')::bigint) END) AS held_from,
           -- Its cause is over, and it was not checked since.
           (p.root_over_at IS NOT NULL AND p.trigger = ''
            AND coalesce(own.last_check < p.root_over_at, false))
           -- What it depends on: the parents of a host that is down, the host
           -- and the services of anything else. One parent known to be up is
           -- enough.
           OR CASE WHEN p.trigger = '' AND EXISTS (SELECT 1 FROM redundancy_problems g
                                                   WHERE g.host_id = p.host_id AND g.service = p.service) THEN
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
