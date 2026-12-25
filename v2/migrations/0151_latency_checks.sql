-- Latency checks (phase 4, F5): 20 pings a minute, kept as five numbers.
-- The new kind joins whatever kinds there are, as in 0082.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''latency''))', kinds);
END $$;

-- The Latency page lists them all.
CREATE INDEX services_latency ON services (host_id) WHERE kind = 'latency';
