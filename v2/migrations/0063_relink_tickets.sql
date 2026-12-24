-- Sentinel 2, migration 0063: links a problem to its ticket again (phase 2,
-- D13). Entering the number of the ticket that Sentinel had opened used to
-- cut the two apart, so the ticket was never closed. Developer notes:
-- v2/docs/dev/ticketing.md.

-- Links a problem to the ticket whose number it has, if Sentinel opened that
-- one for it, and queues what the desk missed meanwhile. False: it is no
-- such ticket, or they are linked. Whoever calls this adds a `ticket` event
-- with the key `linked`, which ends the time that was missed.
CREATE FUNCTION relink_ticket(problem BIGINT) RETURNS BOOLEAN LANGUAGE plpgsql AS $$
DECLARE
    found_id BIGINT;
BEGIN
    SELECT t.id INTO found_id
    FROM problems p JOIN tickets t ON t.number = ltrim(p.ticket, '# ')
    WHERE p.id = problem AND t.state IN ('open', 'on_hold', 'closed')
      AND NOT EXISTS (SELECT 1 FROM ticket_problems l WHERE l.problem_id = p.id)
      AND EXISTS (SELECT 1 FROM problem_events e
                  WHERE e.problem_id = p.id AND e.kind = 'ticket' AND e.detail ? 'desk'
                    AND e.detail ->> 'ticket' = t.number)
    ORDER BY t.id DESC LIMIT 1;
    IF found_id IS NULL THEN
        RETURN false;
    END IF;
    INSERT INTO ticket_problems (problem_id, ticket_id) VALUES (problem, found_id);
    INSERT INTO ticket_jobs (ticket_id, kind, problem_id, event_id)
    SELECT found_id, 'event', problem, e.id
    FROM problem_events e
    WHERE e.problem_id = problem
      AND e.kind IN ('severity', 'acknowledged', 'unacknowledged', 'comment', 'closed')
      AND NOT e.detail ? 'desk'
      -- Since a person first entered a ticket after the last time that
      -- Sentinel had one.
      AND e.id > (SELECT min(c.id) FROM problem_events c
                  WHERE c.problem_id = problem AND c.kind = 'ticket' AND NOT c.detail ?| ARRAY['desk', 'linked']
                    AND c.id > (SELECT max(o.id) FROM problem_events o
                                WHERE o.problem_id = problem AND o.kind = 'ticket'
                                  AND o.detail ?| ARRAY['desk', 'linked']))
      AND EXISTS (SELECT 1 FROM tickets t JOIN ticket_desks d ON d.id = t.desk_id
                  WHERE t.id = found_id AND d.enabled AND d.secrets IS NOT NULL)
    ORDER BY e.id;
    RETURN true;
END $$;

-- Those that were cut off and are still open at the desk.
DO $$
DECLARE
    p RECORD;
BEGIN
    FOR p IN SELECT q.id, q.ticket, q.ticket_url FROM problems q
             WHERE EXISTS (SELECT 1 FROM tickets t WHERE t.number = ltrim(q.ticket, '# ')
                             AND t.state IN ('open', 'on_hold'))
             ORDER BY q.id
    LOOP
        IF relink_ticket(p.id) THEN
            INSERT INTO problem_events (problem_id, kind, text, detail)
            VALUES (p.id, 'ticket', 'Sentinel keeps this ticket up to date again.',
                    jsonb_build_object('ticket', p.ticket, 'url', p.ticket_url, 'desk', true, 'linked', true));
        END IF;
    END LOOP;
END $$;
