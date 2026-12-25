-- Sentinel 2, migration 0093: names of what is on the network, asked for by
-- address (phase 4, B3). Developer notes: v2/docs/dev/connections.md.
CREATE TABLE station_names (
    address  INET PRIMARY KEY,
    -- Its name in DNS, and what it calls itself over NetBIOS.
    dns      TEXT CHECK (length(dns) <= 255),
    netbios  TEXT CHECK (length(netbios) <= 15),
    asked_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX station_names_asked ON station_names (asked_at);
