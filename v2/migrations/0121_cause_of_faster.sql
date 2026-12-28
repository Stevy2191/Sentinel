-- Finding out which problem causes which took a second with 200 problems open
-- and 500 devices, every 15 seconds, and grew with both. Same answers, faster:
--
-- - PL/pgSQL keeps the plan of a statement for the whole connection. PostgreSQL
--   16 plans the body of an SQL function again each time another one calls it.
-- - What a service depends on is now looked up by the service, not found by going
--   through what all services depend on.

CREATE OR REPLACE FUNCTION cause_of(host BIGINT, svc TEXT)
 RETURNS BIGINT
 LANGUAGE plpgsql
 STABLE
AS $$
DECLARE
    grp   BIGINT;
    cause BIGINT;
    sid   BIGINT;
BEGIN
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

CREATE OR REPLACE FUNCTION root_problem(host bigint)
 RETURNS bigint
 LANGUAGE plpgsql
 STABLE
AS $$
BEGIN
    RETURN (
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
    );
END
$$;

CREATE OR REPLACE FUNCTION redundancy_cause(grp bigint)
 RETURNS bigint
 LANGUAGE plpgsql
 STABLE
AS $$
BEGIN
    RETURN (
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
    );
END
$$;

CREATE OR REPLACE FUNCTION host_cut_off(host bigint)
 RETURNS boolean
 LANGUAGE plpgsql
 STABLE
AS $$
BEGIN
    RETURN (
    SELECT coalesce(bool_and(s.state IN ('DOWN', 'UNREACHABLE')), false) OR site_cut_off(host) IS NOT NULL
    FROM host_parent_states s WHERE s.host_id = host
    );
END
$$;

CREATE OR REPLACE FUNCTION site_cut_off(host bigint)
 RETURNS bigint
 LANGUAGE plpgsql
 STABLE
AS $$
BEGIN
    RETURN (
    SELECT coalesce(g.root_id, g.problem_id) FROM redundancy_problems g
    WHERE g.state = 'all_down' AND g.problem_id IS NOT NULL AND g.cuts_off IS NOT NULL
      AND host_within(host, g.cuts_off)
    ORDER BY g.problem_id LIMIT 1
    );
END
$$;
