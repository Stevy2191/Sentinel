-- Sentinel 2, migration 0071: rules for some of a host's checks (task B5).
--
-- Rules of rule sets that are about checks can say which ones: those whose
-- name matches, those of some types. Without either a rule is for all.
-- Developer notes: v2/docs/dev/rules.md.

ALTER TABLE rules
    -- A regular expression on the check's name (any case); none = any name.
    ADD COLUMN check_name TEXT CHECK (check_name IS NULL OR length(check_name) BETWEEN 1 AND 200),
    -- Kinds of services, such as 'http'; empty = any. Checked in code.
    ADD COLUMN check_types TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(check_types) <= 20);
