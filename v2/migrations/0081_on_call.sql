-- Sentinel 2, migration 0081: on-call (phase 3, I5): who of a user group is
-- on duty, in turns. Off until the setting on_call.enabled is on. Developer
-- notes: v2/docs/dev/on-call.md.

-- The turns of one group. Without a row, the whole group is always told.
CREATE TABLE on_call_rotations (
    group_id   BIGINT PRIMARY KEY REFERENCES user_groups (id) ON DELETE RESTRICT,
    -- In order. No foreign key: taking someone out would move everybody
    -- else's turn. During the turn of someone who is gone or no longer in
    -- the group, the whole group is told.
    people     BIGINT[] NOT NULL CHECK (cardinality(people) BETWEEN 1 AND 50),
    -- A turn lasts this long: 7 is a week.
    every_days INT NOT NULL CHECK (every_days BETWEEN 1 AND 90),
    -- The first turn begins then; the next ones at the same time of day.
    starts_on  DATE NOT NULL,
    handover   TIME NOT NULL,
    -- NULL: the time zone of the top folder (Settings).
    time_zone  TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Someone else is on duty for a while. They never overlap in one group.
CREATE TABLE on_call_covers (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    group_id   BIGINT NOT NULL REFERENCES on_call_rotations (group_id) ON DELETE CASCADE,
    user_id    BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    starts_at  TIMESTAMPTZ NOT NULL,
    ends_at    TIMESTAMPTZ NOT NULL,
    CHECK (ends_at > starts_at)
);
CREATE INDEX on_call_covers_group ON on_call_covers (group_id, ends_at);
CREATE INDEX on_call_covers_user ON on_call_covers (user_id);

-- The turns that touch a span of time. Counted in local time, so a handover
-- at 8:00 stays at 8:00 through daylight saving time.
CREATE FUNCTION on_call_turns(r on_call_rotations, from_time TIMESTAMPTZ, to_time TIMESTAMPTZ)
RETURNS TABLE (user_id BIGINT, starts_at TIMESTAMPTZ, ends_at TIMESTAMPTZ)
LANGUAGE sql STABLE AS $$
    WITH z AS (
        SELECT coalesce(r.time_zone,
                        (SELECT value #>> '{}' FROM folder_settings WHERE folder_id = 1 AND key = 'time_zone'),
                        'UTC') AS tz,
               r.starts_on + r.handover AS first
    ), span AS (
        SELECT tz, first,
               floor(extract(epoch FROM (from_time AT TIME ZONE tz) - first) / 86400 / r.every_days)::INT AS n1,
               floor(extract(epoch FROM (to_time AT TIME ZONE tz) - first) / 86400 / r.every_days)::INT AS n2
        FROM z
    ), turns AS (
        SELECT n,
               (first + make_interval(days => n * r.every_days)) AT TIME ZONE tz AS s,
               (first + make_interval(days => (n + 1) * r.every_days)) AT TIME ZONE tz AS e
        FROM span, generate_series(greatest(n1 - 1, 0), n2 + 1) AS n
    )
    SELECT r.people[n % cardinality(r.people) + 1], s, e FROM turns
    WHERE e > from_time AND s < to_time ORDER BY n
$$;
