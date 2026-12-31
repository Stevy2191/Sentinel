-- Sentinel 2, migration 0280: which internet line a VPN tunnel runs over, so
-- that a line that is down is one problem with its tunnels as symptoms, at
-- both ends. Developer notes: v2/docs/dev/vpn-tunnels.md.

-- Sentinel fills this in by itself (`sentinel_store::lines`): a check that
-- needs a line, and a check that tells whether that line works. It is kept
-- when the address is gone, as a line that is down can lose it.
CREATE TABLE line_links (
    service_id    BIGINT NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    depends_on_id BIGINT NOT NULL REFERENCES services (id) ON DELETE CASCADE,
    -- The port with the line.
    interface_id  BIGINT NOT NULL REFERENCES interfaces (id) ON DELETE CASCADE,
    -- The line at the other end of the tunnel.
    far           BOOLEAN NOT NULL,
    -- The end of the tunnel on that line. NULL: the check is of the line itself.
    address       INET,
    PRIMARY KEY (service_id, depends_on_id),
    CHECK (service_id <> depends_on_id)
);
CREATE INDEX line_links_depends_on ON line_links (depends_on_id);
CREATE INDEX line_links_interface ON line_links (interface_id);

-- To find the few tunnels among all checks.
CREATE INDEX services_tunnels ON services (host_id)
    WHERE kind = 'snmp' AND params ->> 'metric' IN ('tunnel_state', 'sdwan_line_state', 'link_monitor_state');

-- To find the check of a port.
CREATE INDEX services_ports ON services ((params ->> 'instance')) WHERE kind = 'snmp' AND params ->> 'part' = 'port';

-- Whether a line is down: its port is, or one of the firewall's own checks
-- fails through it and none gets through. One that fails alone says more about
-- what it asks than about the line.
CREATE FUNCTION line_is_down(line BIGINT) RETURNS BOOLEAN LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN EXISTS (SELECT 1 FROM interfaces i WHERE i.id = line AND i.admin_status <> 'down'
                     AND i.oper_status IN ('down', 'lower_layer_down', 'not_present'))
        OR (SELECT coalesce(bool_and(cs.state = 'CRITICAL'), false)
            FROM (SELECT depends_on_id AS id FROM line_links WHERE interface_id = line
                  UNION SELECT service_id FROM line_links WHERE interface_id = line AND address IS NULL) l
            JOIN services s ON s.id = l.id AND s.state = 'enabled' AND s.params ->> 'part' = 'health'
            JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
                                AND cs.state IN ('OK', 'WARNING', 'CRITICAL'));
END
$$;

CREATE OR REPLACE VIEW service_links AS
    SELECT service_id, depends_on_id, false AS automatic, NULL::BIGINT AS line_id FROM service_dependencies
    UNION ALL
    SELECT s.id, a.id, true, NULL
    FROM services s
    JOIN services a ON a.host_id = s.host_id AND a.kind = s.kind AND a.id <> s.id
         AND a.params ->> 'part' = CASE a.kind WHEN 'agent' THEN 'reports' ELSE 'answers' END
    WHERE s.kind IN ('snmp', 'agent', 'media')
    UNION ALL
    SELECT service_id, depends_on_id, true, interface_id FROM line_links;

-- As in 0066. A line only matters to what is down altogether: a tunnel that is
-- partly up gets through, so its trouble is its own.
CREATE OR REPLACE VIEW service_dependency_states AS
    SELECT s.host_id, s.name AS service, a.host_id AS on_host_id, a.name AS on_service,
           CASE WHEN d.line_id IS NOT NULL AND cs.state = 'CRITICAL' AND NOT line_is_down(d.line_id)
                THEN 'WARNING' ELSE cs.state END AS state,
           cs.last_check
    FROM service_links d
    JOIN services s ON s.id = d.service_id
    JOIN services a ON a.id = d.depends_on_id AND a.state = 'enabled'
    JOIN hosts h ON h.id = a.host_id AND h.state = 'enabled'
    JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.name AND cs.state <> 'PENDING'
    WHERE d.line_id IS NULL
       OR EXISTS (SELECT 1 FROM check_status o WHERE o.host_id = s.host_id AND o.service = s.name
                                                 AND o.state = 'CRITICAL');

-- As in 0270, with lines.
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
          AND (d.line_id IS NULL
               OR (line_is_down(d.line_id)
                   AND EXISTS (SELECT 1 FROM check_status o WHERE o.host_id = host AND o.service = svc
                                                              AND o.state = 'CRITICAL')))
        ORDER BY p.id LIMIT 1);
END
$$;
