-- Sentinel 2, migration 0079: the name that Sentinel gave the check of a port,
-- with what the device calls the port. A check that has another name was
-- named by a person, and keeps it. NULL: "Interface" and the port's name.
ALTER TABLE interfaces ADD COLUMN check_name TEXT;
