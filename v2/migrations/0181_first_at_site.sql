-- Sentinel 2, migration 0181: the first device at each site. Developer notes:
-- v2/docs/dev/connections.md.

-- No link that devices report leads from Sentinel to a site behind a VPN. A
-- person says which device there comes first, and the rest of the site is
-- worked out from it as if Sentinel were there.
CREATE TABLE first_at_site (
    host_id BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    at      TIMESTAMPTZ NOT NULL
);
