-- Sentinel 2, migration 0154: outside services, "is it them or us?" (phase 4,
-- F9). Developer notes: v2/docs/dev/outside-services.md.

-- What a vendor says about its own service. The new kind joins whatever
-- kinds there are, as in 0082.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''vendor''))', kinds);
END $$;

-- The hosts that stand for a service of somebody else.
CREATE TABLE outside_services (
    host_id    BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    -- What stops working here without it, in a person's words.
    affects    TEXT NOT NULL DEFAULT '' CHECK (length(affects) <= 200),
    -- The status page for people; '' when there is none.
    page       TEXT NOT NULL DEFAULT '' CHECK (length(page) <= 2000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
