-- Sentinel 2, migration 0080: the page people with a role land on after
-- signing in (phase 3, I4). Developer notes: v2/docs/dev/roles.md.

-- NULL: no choice; the Overview opens. What a person picks for themselves
-- goes first.
ALTER TABLE roles ADD COLUMN start_page TEXT;
