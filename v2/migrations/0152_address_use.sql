-- Sentinel 2, migration 0152: which addresses of which subnet are in use
-- (phase 4, F7). Developer notes: v2/docs/dev/address-use.md.

-- The addresses that routers have themselves, with the prefix: they say which
-- subnets there are.
CREATE TABLE interface_addresses (
    host_id      BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    address      INET NOT NULL,
    interface_id BIGINT NOT NULL REFERENCES interfaces (id) ON DELETE CASCADE,
    at           TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (host_id, address)
);
CREATE INDEX interface_addresses_interface ON interface_addresses (interface_id);

-- What people say about a subnet, or a subnet that no router tells of.
CREATE TABLE subnets (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    network    CIDR NOT NULL UNIQUE CHECK (family(network) = 4 AND masklen(network) BETWEEN 8 AND 30),
    -- '' and NULL: what the router says.
    name       TEXT NOT NULL DEFAULT '' CHECK (length(name) <= 100),
    vlan       INTEGER CHECK (vlan BETWEEN 1 AND 4094),
    folder_id  BIGINT REFERENCES folders (id) ON DELETE SET NULL,
    -- What its DHCP server hands out.
    dhcp_first INET,
    dhcp_last  INET,
    -- Not in the list.
    hidden     BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((dhcp_first IS NULL) = (dhcp_last IS NULL)),
    CHECK (dhcp_first IS NULL OR (dhcp_first <= dhcp_last AND dhcp_first <<= network AND dhcp_last <<= network))
);
CREATE INDEX subnets_folder ON subnets (folder_id) WHERE folder_id IS NOT NULL;

-- What DNS says to the name that it gives for an address. NULL: not asked, or
-- no answer.
ALTER TABLE station_names ADD COLUMN points_to INET[];
