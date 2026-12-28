-- Sentinel 2, migration 0082: custom fields (phase 3, I3).
--
-- People choose what to write down about a host: asset tag, owner, warranty.
-- A date field can remind before the date: each host with a date then has a
-- service of kind 'date', which Sentinel adds and removes itself.
-- Developer notes: v2/docs/dev/custom-fields.md.

CREATE TABLE custom_fields (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name        TEXT NOT NULL
                CHECK (length(name) BETWEEN 1 AND 64 AND name = btrim(name) AND name !~ '[[:cntrl:]]'),
    holds       TEXT NOT NULL CHECK (holds IN ('text', 'choice', 'date')),
    -- Of a 'choice', in order.
    choices     TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(choices) <= 100),
    -- 'devices': kind 'device'. 'web': websites, domain names, certificates.
    shown_on    TEXT NOT NULL DEFAULT 'all' CHECK (shown_on IN ('all', 'devices', 'web')),
    -- Remind this many days before the date; both or neither.
    warn_days   INTEGER CHECK (warn_days BETWEEN 1 AND 3650),
    high_days   INTEGER CHECK (high_days BETWEEN 0 AND 3650),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((holds = 'choice') = (cardinality(choices) > 0)),
    CHECK ((warn_days IS NULL) = (high_days IS NULL)),
    CHECK (warn_days IS NULL OR (holds = 'date' AND high_days <= warn_days))
);
CREATE UNIQUE INDEX custom_fields_name ON custom_fields (lower(name));

-- What is filled in. A date is stored as 2027-03-01.
CREATE TABLE host_custom_fields (
    host_id     BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    field_id    BIGINT NOT NULL REFERENCES custom_fields (id) ON DELETE CASCADE,
    value       TEXT NOT NULL
                CHECK (length(value) BETWEEN 1 AND 500 AND value = btrim(value) AND value !~ '[[:cntrl:]]'),
    PRIMARY KEY (host_id, field_id)
);
CREATE INDEX host_custom_fields_field ON host_custom_fields (field_id);

-- Whether a field is for this kind of host.
CREATE FUNCTION custom_field_fits(shown_on TEXT, host_kind TEXT) RETURNS BOOLEAN
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE shown_on WHEN 'devices' THEN host_kind = 'device'
                         WHEN 'web' THEN host_kind IN ('website', 'domain', 'certificate')
                         ELSE true END
$$;

INSERT INTO custom_fields (name, holds, shown_on, warn_days, high_days) VALUES
    ('Asset tag', 'text', 'all', NULL, NULL),
    ('Owner', 'text', 'all', NULL, NULL),
    ('Purchased', 'date', 'devices', NULL, NULL),
    ('Warranty ends', 'date', 'devices', 60, 14);

-- The new kind joins whatever kinds there are: other migrations of this
-- phase add theirs, and a server may get them in another order.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''date''))', kinds);
END $$;
