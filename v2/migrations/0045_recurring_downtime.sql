-- Sentinel 2, migration 0045: recurring downtime (phase 2, C2).
--
-- A series says when a downtime comes back. The server makes ordinary
-- downtimes from it a week ahead (crate::downtime::series), so everything
-- that asks about downtime needs to know nothing of series. Developer
-- notes: v2/docs/dev/downtime.md.

CREATE TABLE downtime_series (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    reason      TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 500),
    repeats     TEXT NOT NULL CHECK (repeats IN ('daily', 'weekly', 'monthly')),
    -- mon to sun: none when daily, one or more when weekly, one when
    -- monthly.
    days        TEXT[] NOT NULL DEFAULT '{}'
                CHECK (days <@ ARRAY['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']),
    -- Monthly: the 1st to 4th of that day in the month, or -1, the last.
    week        INT CHECK (week IN (1, 2, 3, 4, -1)),
    -- HH:MM; until 24:00 is midnight, and one that is not after "from" is
    -- on the next day.
    from_time   TEXT NOT NULL CHECK (from_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    to_time     TEXT NOT NULL CHECK (to_time ~ '^(([01][0-9]|2[0-3]):[0-5][0-9]|24:00)$'),
    time_zone   TEXT NOT NULL,
    first_day   DATE NOT NULL,
    last_day    DATE,
    author_id   BIGINT,
    author      TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Last change of when it comes back; nothing begins before it.
    changed_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at    TIMESTAMPTZ,
    ended_by    TEXT,
    CHECK (last_day >= first_day),
    CHECK ((repeats = 'monthly') = (week IS NOT NULL)),
    CHECK (CASE repeats WHEN 'daily' THEN cardinality(days) = 0
                        WHEN 'weekly' THEN cardinality(days) >= 1
                        ELSE cardinality(days) = 1 END),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL))
);

-- As downtime_targets, for the downtimes that are yet to be made.
CREATE TABLE downtime_series_targets (
    series_id    BIGINT NOT NULL REFERENCES downtime_series (id) ON DELETE CASCADE,
    position     INT NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('host', 'service', 'folder', 'tag', 'host_group')),
    ref_id       BIGINT NOT NULL,
    tag_group_id BIGINT,
    name         TEXT NOT NULL,
    PRIMARY KEY (series_id, position),
    CHECK ((kind = 'tag') = (tag_group_id IS NOT NULL))
);

-- The series a downtime was made from, and for which day. Those that were
-- over when the series changed keep no day, so that it can come back on the
-- same one at another time.
ALTER TABLE downtimes
    ADD COLUMN series_id  BIGINT REFERENCES downtime_series (id) ON DELETE RESTRICT,
    ADD COLUMN series_day DATE,
    ADD CHECK (series_day IS NULL OR series_id IS NOT NULL);
CREATE UNIQUE INDEX downtimes_series ON downtimes (series_id, series_day);

-- A local time as a moment. When clocks go back it happens twice: `late`
-- picks the second. When they go forward it may not happen at all: then it
-- is as long after midnight as it would have been.
CREATE FUNCTION local_moment(at_time TIMESTAMP, zone TEXT, late BOOLEAN) RETURNS TIMESTAMPTZ
LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN late THEN max(t) ELSE min(t) END
    FROM (SELECT at_time AT TIME ZONE zone AS base) b
    CROSS JOIN LATERAL (VALUES (base), (base - interval '30 minutes'), (base - interval '1 hour'),
                               (base + interval '30 minutes'), (base + interval '1 hour')) v (t)
    WHERE t = base OR t AT TIME ZONE zone = at_time
$$;

-- The days between two days on which a series comes back, and when. A time
-- that the clocks jump over altogether is left out.
CREATE FUNCTION downtime_series_days(s downtime_series, from_day DATE, to_day DATE)
RETURNS TABLE (day DATE, starts_at TIMESTAMPTZ, ends_at TIMESTAMPTZ)
LANGUAGE sql STABLE AS $$
    SELECT x.day, x.starts_at, x.ends_at FROM (
        SELECT g.day,
               local_moment(g.day + s.from_time::interval, s.time_zone, false) AS starts_at,
               local_moment(g.day + s.to_time::interval
                            + CASE WHEN s.to_time <= s.from_time THEN interval '1 day' ELSE interval '0' END,
                            s.time_zone, true) AS ends_at
        FROM (SELECT d::date AS day
              FROM generate_series(greatest(from_day, s.first_day)::timestamp,
                                   least(to_day, s.last_day)::timestamp, interval '1 day') d) g
        WHERE s.repeats = 'daily'
           OR (to_char(g.day, 'dy') = ANY (s.days)
               AND CASE WHEN s.week IS NULL THEN true
                        WHEN s.week = -1 THEN extract(month FROM g.day + 7) <> extract(month FROM g.day)
                        ELSE (extract(day FROM g.day)::int + 6) / 7 = s.week END)
    ) x
    WHERE x.ends_at > x.starts_at
$$;
