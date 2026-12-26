-- Sentinel 2, migration 0160: hypervisors get a category of their own.
--
-- Until now the role "hypervisor" filled in the category "Servers". Whatever
-- people set up for "Servers" (host groups and with them permissions, rules,
-- alert actions, downtimes) keeps covering hypervisors: "Hypervisors"
-- is added beside it. Developer notes: v2/docs/dev/tags.md.

-- One that people made themselves becomes the built-in one.
UPDATE tag_choices c SET built_in = 'hypervisors'
    FROM tag_groups g
    WHERE g.id = c.group_id AND g.built_in = 'category'
      AND c.built_in IS NULL AND lower(c.name) = 'hypervisors';

-- Otherwise it goes right after "Servers".
UPDATE tag_choices c SET position = c.position + 1
    FROM tag_groups g, tag_choices s
    WHERE g.built_in = 'category' AND c.group_id = g.id
      AND s.group_id = g.id AND s.built_in = 'servers' AND c.position > s.position
      AND NOT EXISTS (SELECT 1 FROM tag_choices x WHERE x.group_id = g.id AND x.built_in = 'hypervisors');
INSERT INTO tag_choices (group_id, built_in, name, position)
    SELECT g.id, 'hypervisors',
           -- Someone may have given a built-in choice this name.
           CASE WHEN EXISTS (SELECT 1 FROM tag_choices x WHERE x.group_id = g.id AND lower(x.name) = 'hypervisors')
                THEN 'Hypervisors (2)' ELSE 'Hypervisors' END,
           s.position + 1
    FROM tag_groups g JOIN tag_choices s ON s.group_id = g.id AND s.built_in = 'servers'
    WHERE g.built_in = 'category'
    ON CONFLICT (group_id, built_in) DO NOTHING;

-- As shipped, for "Reset built-ins to defaults".
UPDATE tag_choices c SET shipped_position = c.shipped_position + 1
    FROM tag_groups g
    WHERE g.id = c.group_id AND g.built_in = 'category' AND c.built_in IS NOT NULL AND c.shipped_position > 2;
UPDATE tag_choices c SET shipped_name = 'Hypervisors', shipped_position = 3
    FROM tag_groups g
    WHERE g.id = c.group_id AND g.built_in = 'category' AND c.built_in = 'hypervisors';

-- What Sentinel filled in, on the hosts whose role is hypervisor: their own
-- when a person set it, else that of the nearest folder, else the automatic
-- one. What people set stays.
WITH RECURSIVE above AS (
    SELECT h.id AS host_id, h.folder_id, 0 AS far FROM hosts h
    UNION ALL
    SELECT a.host_id, f.parent_id, a.far + 1
    FROM above a JOIN folders f ON f.id = a.folder_id WHERE f.parent_id IS NOT NULL
), said AS (
    SELECT t.host_id, t.choice_id, CASE t.source WHEN 'manual' THEN -1 ELSE 1000000 END AS far
    FROM host_tags t JOIN tag_groups g ON g.id = t.group_id AND g.built_in = 'role'
    UNION ALL
    SELECT a.host_id, t.choice_id, a.far
    FROM above a JOIN folder_tags t ON t.folder_id = a.folder_id
    JOIN tag_groups g ON g.id = t.group_id AND g.built_in = 'role'
), role AS (
    SELECT DISTINCT ON (host_id) host_id, choice_id FROM said ORDER BY host_id, far
)
UPDATE host_tags t SET choice_id = hyp.id
    FROM role r
    JOIN tag_choices rc ON rc.id = r.choice_id AND rc.built_in = 'hypervisor',
    tag_groups g
    JOIN tag_choices srv ON srv.group_id = g.id AND srv.built_in = 'servers'
    JOIN tag_choices hyp ON hyp.group_id = g.id AND hyp.built_in = 'hypervisors'
    WHERE g.built_in = 'category' AND t.host_id = r.host_id AND t.group_id = g.id
      AND t.source = 'auto' AND t.choice_id = srv.id;

-- "Servers" becomes "Servers or Hypervisors" where people chose it.
CREATE TEMP TABLE both_categories ON COMMIT DROP AS
    SELECT g.id AS group_id, g.name AS group_name, srv.id AS servers, hyp.id AS hypervisors, hyp.name AS name
    FROM tag_groups g
    JOIN tag_choices srv ON srv.group_id = g.id AND srv.built_in = 'servers'
    JOIN tag_choices hyp ON hyp.group_id = g.id AND hyp.built_in = 'hypervisors'
    WHERE g.built_in = 'category';

INSERT INTO host_group_conditions (group_id, kind, tag_group_id, choice_id)
    SELECT DISTINCT c.group_id, 'tag', b.group_id, b.hypervisors
    FROM host_group_conditions c JOIN both_categories b ON c.tag_group_id = b.group_id AND c.choice_id = b.servers
    WHERE NOT EXISTS (SELECT 1 FROM host_group_conditions x
                      WHERE x.group_id = c.group_id AND x.tag_group_id = b.group_id AND x.choice_id = b.hypervisors);

INSERT INTO rule_conditions (rule_id, kind, tag_group_id, choice_id)
    SELECT DISTINCT c.rule_id, 'tag', b.group_id, b.hypervisors
    FROM rule_conditions c JOIN both_categories b ON c.tag_group_id = b.group_id AND c.choice_id = b.servers
    WHERE NOT EXISTS (SELECT 1 FROM rule_conditions x
                      WHERE x.rule_id = c.rule_id AND x.tag_group_id = b.group_id AND x.choice_id = b.hypervisors);

UPDATE alert_actions a SET conditions = (
        SELECT jsonb_agg(CASE WHEN c.value->>'kind' = 'tag' AND c.value->'group_id' = to_jsonb(b.group_id)
                                   AND c.value->'choice_ids' @> to_jsonb(b.servers)
                                   AND NOT c.value->'choice_ids' @> to_jsonb(b.hypervisors)
                              THEN jsonb_set(c.value, '{choice_ids}', c.value->'choice_ids' || to_jsonb(b.hypervisors))
                              ELSE c.value END ORDER BY c.n)
        FROM jsonb_array_elements(a.conditions) WITH ORDINALITY AS c (value, n))
    FROM both_categories b
    WHERE EXISTS (SELECT 1 FROM jsonb_array_elements(a.conditions) AS c (value)
                  WHERE c.value->>'kind' = 'tag' AND c.value->'group_id' = to_jsonb(b.group_id)
                    AND c.value->'choice_ids' @> to_jsonb(b.servers));

-- Downtimes that go on or are to come: which hosts they hold for is worked
-- out again from these. Those that are over stay as they were.
INSERT INTO downtime_targets (downtime_id, position, kind, ref_id, tag_group_id, name)
    SELECT t.downtime_id, (SELECT max(x.position) + 1 FROM downtime_targets x WHERE x.downtime_id = t.downtime_id),
           'tag', b.hypervisors, b.group_id, b.group_name || ': ' || b.name
    FROM (SELECT DISTINCT downtime_id, tag_group_id, ref_id FROM downtime_targets WHERE kind = 'tag') t
    JOIN both_categories b ON t.tag_group_id = b.group_id AND t.ref_id = b.servers
    JOIN downtimes d ON d.id = t.downtime_id AND d.ended_at IS NULL AND d.ends_at > now()
    WHERE NOT EXISTS (SELECT 1 FROM downtime_targets x
                      WHERE x.downtime_id = t.downtime_id AND x.tag_group_id = b.group_id AND x.ref_id = b.hypervisors);

INSERT INTO downtime_series_targets (series_id, position, kind, ref_id, tag_group_id, name)
    SELECT t.series_id, (SELECT max(x.position) + 1 FROM downtime_series_targets x WHERE x.series_id = t.series_id),
           'tag', b.hypervisors, b.group_id, b.group_name || ': ' || b.name
    FROM (SELECT DISTINCT series_id, tag_group_id, ref_id FROM downtime_series_targets WHERE kind = 'tag') t
    JOIN both_categories b ON t.tag_group_id = b.group_id AND t.ref_id = b.servers
    WHERE NOT EXISTS (SELECT 1 FROM downtime_series_targets x
                      WHERE x.series_id = t.series_id AND x.tag_group_id = b.group_id AND x.ref_id = b.hypervisors);
