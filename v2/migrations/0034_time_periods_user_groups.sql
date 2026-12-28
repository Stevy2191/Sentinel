-- Sentinel 2, migration 0034: time periods and user groups (phase 2, A3
-- and A4). Developer notes: v2/docs/dev/time-periods-and-groups.md.

CREATE TABLE time_periods (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- The ones Sentinel comes with; they cannot be deleted, and "always"
    -- cannot be changed.
    built_in    TEXT UNIQUE CHECK (built_in IN ('always', 'business_hours', 'after_hours')),
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    description TEXT NOT NULL DEFAULT '',
    -- NULL: the time zone of the top folder (Settings).
    time_zone   TEXT,
    -- Set: every time that is not in that period; hours and dates are empty.
    outside_of  BIGINT REFERENCES time_periods (id) ON DELETE RESTRICT,
    -- [{"days": ["mon"], "from": "08:00", "to": "17:00"}]; to 24:00 is
    -- midnight, and a "to" that is not after "from" is on the next day.
    hours       JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(hours) = 'array'),
    -- Days that differ from the week: [{"name": "Christmas", "first":
    -- "2026-12-24", "last": "2026-12-26", "every_year": true, "from": null,
    -- "to": null}]; no from and to: nothing of that day is in the period.
    dates       JSONB NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(dates) = 'array'),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (outside_of IS NULL OR (hours = '[]' AND dates = '[]' AND time_zone IS NULL)),
    CHECK (outside_of <> id)
);
CREATE UNIQUE INDEX time_periods_name ON time_periods (lower(name));

INSERT INTO time_periods (built_in, name, description, hours) VALUES
    ('always', 'Always', 'Every hour of every day.',
     '[{"days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "from": "00:00", "to": "24:00"}]'),
    ('business_hours', 'Business hours', '',
     '[{"days": ["mon", "tue", "wed", "thu", "fri"], "from": "08:00", "to": "17:00"}]');
INSERT INTO time_periods (built_in, name, description, outside_of)
    SELECT 'after_hours', 'After hours', 'Every time outside business hours.', id
    FROM time_periods WHERE built_in = 'business_hours';

-- The entry of `dates` that a day falls under; the first one counts.
CREATE FUNCTION time_period_date(dates JSONB, day DATE) RETURNS JSONB
LANGUAGE sql IMMUTABLE AS $$
    SELECT d FROM jsonb_array_elements(dates) WITH ORDINALITY AS e (d, n)
    WHERE CASE
        WHEN NOT (d ->> 'every_year')::boolean
            THEN day BETWEEN (d ->> 'first')::date AND (d ->> 'last')::date
        -- December 30 to January 2 goes over the new year.
        WHEN to_char((d ->> 'first')::date, 'MMDD') <= to_char((d ->> 'last')::date, 'MMDD')
            THEN to_char(day, 'MMDD') BETWEEN to_char((d ->> 'first')::date, 'MMDD')
                                          AND to_char((d ->> 'last')::date, 'MMDD')
        ELSE to_char(day, 'MMDD') >= to_char((d ->> 'first')::date, 'MMDD')
          OR to_char(day, 'MMDD') <= to_char((d ->> 'last')::date, 'MMDD')
    END
    ORDER BY n LIMIT 1
$$;

-- Whether a time is in a period. One that does not exist holds nobody back.
CREATE FUNCTION in_time_period(period BIGINT, at_time TIMESTAMPTZ) RETURNS BOOLEAN
LANGUAGE plpgsql STABLE AS $$
DECLARE
    p     time_periods;
    local TIMESTAMP;
BEGIN
    SELECT * INTO p FROM time_periods WHERE id = period;
    IF NOT FOUND THEN
        RETURN true;
    END IF;
    IF p.outside_of IS NOT NULL THEN
        RETURN NOT in_time_period(p.outside_of, at_time);
    END IF;
    local := at_time AT TIME ZONE coalesce(
        p.time_zone,
        (SELECT value #>> '{}' FROM folder_settings WHERE folder_id = 1 AND key = 'time_zone'),
        'UTC');
    RETURN EXISTS (
        -- Yesterday counts too: its hours can go past midnight.
        SELECT 1 FROM (VALUES (local::date), (local::date - 1)) AS d (day)
        CROSS JOIN LATERAL (SELECT time_period_date(p.dates, d.day) AS special) s
        CROSS JOIN LATERAL (
            SELECT (s.special ->> 'from')::interval AS from_time, (s.special ->> 'to')::interval AS to_time
            WHERE s.special ->> 'from' IS NOT NULL
            UNION ALL
            SELECT (h ->> 'from')::interval, (h ->> 'to')::interval
            FROM jsonb_array_elements(p.hours) AS h
            WHERE s.special IS NULL AND h -> 'days' ? to_char(d.day, 'dy')
        ) r
        WHERE local >= d.day + r.from_time
          AND local < d.day + r.to_time
                      + CASE WHEN r.to_time <= r.from_time THEN interval '1 day' ELSE interval '0' END
    );
END
$$;

CREATE TABLE user_groups (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    description TEXT NOT NULL DEFAULT '',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX user_groups_name ON user_groups (lower(name));

CREATE TABLE user_group_members (
    group_id BIGINT NOT NULL REFERENCES user_groups (id) ON DELETE CASCADE,
    user_id  BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX user_group_members_user ON user_group_members (user_id);
