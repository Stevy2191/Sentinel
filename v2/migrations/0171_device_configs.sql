-- Sentinel 2, migration 0171: copies of the configurations of network
-- devices, and the rules they must meet (phase 4, G2 to G4). Developer notes:
-- v2/docs/dev/config-backup.md.

-- A copy that failed, a change and a broken rule are checks of the device. The
-- new kind joins whatever kinds there are, as in 0082.
DO $$
DECLARE
    kinds TEXT;
BEGIN
    SELECT string_agg(DISTINCT quote_literal(m[1]), ', ') INTO kinds
    FROM pg_constraint c, regexp_matches(pg_get_constraintdef(c.oid), '''([a-z_]+)''', 'g') m
    WHERE c.conrelid = 'services'::regclass AND c.conname = 'services_kind_check';
    ALTER TABLE services DROP CONSTRAINT services_kind_check;
    EXECUTE format('ALTER TABLE services ADD CONSTRAINT services_kind_check '
                   'CHECK (kind IS NOT NULL AND kind IN (%s, ''config''))', kinds);
END $$;

-- How copying a device goes.
CREATE TABLE config_copies (
    host_id       BIGINT PRIMARY KEY REFERENCES hosts (id) ON DELETE CASCADE,
    tried_at      TIMESTAMPTZ,
    worked_at     TIMESTAMPTZ,
    -- Why the last try failed; '' when it did not.
    error         TEXT NOT NULL DEFAULT '' CHECK (length(error) <= 500),
    -- Nights in a row without a copy.
    failed_nights INTEGER NOT NULL DEFAULT 0 CHECK (failed_nights >= 0),
    -- The sign-in that worked last, tried first.
    credential_id BIGINT REFERENCES credentials (id) ON DELETE SET NULL,
    -- Somebody wants a copy now.
    asked_at      TIMESTAMPTZ,
    running_since TIMESTAMPTZ
);
CREATE INDEX config_copies_credential ON config_copies (credential_id) WHERE credential_id IS NOT NULL;

-- A configuration, each time it was another one.
CREATE TABLE device_configs (
    id       BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    host_id  BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    at       TIMESTAMPTZ NOT NULL,
    -- The last time the device still had it.
    seen_at  TIMESTAMPTZ NOT NULL,
    system   TEXT NOT NULL CHECK (length(system) BETWEEN 1 AND 40),
    -- Packed, then sealed with the secret key: it has passwords in it.
    sealed   BYTEA NOT NULL,
    lines    INTEGER NOT NULL CHECK (lines >= 0),
    -- Against the one before; NULL for the first one.
    added    INTEGER CHECK (added >= 0),
    removed  INTEGER CHECK (removed >= 0),
    -- The parts that changed, without secrets.
    sections TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(sections) <= 20),
    CHECK ((added IS NULL) = (removed IS NULL))
);
CREATE INDEX device_configs_host ON device_configs (host_id, id DESC);
CREATE INDEX device_configs_changes ON device_configs (id DESC) WHERE added IS NOT NULL;

-- What a configuration must have, or must not.
CREATE TABLE config_rules (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    -- All of the lines have to be there; if not, none may.
    must       BOOLEAN NOT NULL,
    lines      TEXT[] NOT NULL CHECK (cardinality(lines) BETWEEN 1 AND 20),
    regex      BOOLEAN NOT NULL DEFAULT false,
    systems    TEXT[] NOT NULL CHECK (cardinality(systems) BETWEEN 1 AND 10),
    -- What a device that breaks it is.
    state      TEXT NOT NULL CHECK (state IN ('none', 'warning', 'critical')),
    enabled    BOOLEAN NOT NULL DEFAULT true,
    -- Goes up when the lines change: older results do not count.
    revision   INTEGER NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX config_rules_name ON config_rules (lower(name));

-- Only devices in one of these; none here means every device.
CREATE TABLE config_rule_groups (
    rule_id       BIGINT NOT NULL REFERENCES config_rules (id) ON DELETE CASCADE,
    host_group_id BIGINT NOT NULL REFERENCES host_groups (id) ON DELETE RESTRICT,
    PRIMARY KEY (rule_id, host_group_id)
);
CREATE INDEX config_rule_groups_group ON config_rule_groups (host_group_id);

-- How the newest configuration of a device does. For every rule of its
-- system: the host groups are looked at when it is read.
CREATE TABLE config_results (
    host_id   BIGINT NOT NULL REFERENCES hosts (id) ON DELETE CASCADE,
    rule_id   BIGINT NOT NULL REFERENCES config_rules (id) ON DELETE CASCADE,
    config_id BIGINT NOT NULL REFERENCES device_configs (id) ON DELETE CASCADE,
    revision  INTEGER NOT NULL,
    ok        BOOLEAN NOT NULL,
    -- [{line, text}], secrets hidden
    found     JSONB NOT NULL DEFAULT '[]',
    missing   TEXT[] NOT NULL DEFAULT '{}',
    PRIMARY KEY (host_id, rule_id)
);
CREATE INDEX config_results_rule ON config_results (rule_id);
CREATE INDEX config_results_config ON config_results (config_id);

-- To begin with. They only show on the page until somebody wants more.
INSERT INTO config_rules (name, must, lines, regex, systems, state) VALUES
    ('No Telnet (Cisco)', false, '{"transport input all","transport input *telnet*"}', false, '{cisco_ios}', 'none'),
    ('No web page without encryption (Cisco)', false, '{"ip http server"}', false, '{cisco_ios}', 'none'),
    ('Passwords are not in plain text (Cisco)', true, '{"service password-encryption"}', false, '{cisco_ios}', 'none'),
    ('SSH version 2 only (Cisco)', true, '{"ip ssh version 2"}', false, '{cisco_ios}', 'none'),
    ('Time servers are set (Cisco)', true, '{"^(sntp|ntp) server "}', true, '{cisco_ios}', 'none'),
    ('Sends its log to a server (Cisco)', true, '{"^logging (host )?\\d"}', true, '{cisco_ios}', 'none'),
    ('No SNMP community that everybody knows', false, '{"^snmp-server community \"?(public|private)\"?( |$)","^set name \"?(public|private)\"?$"}', true, '{cisco_ios,edgeswitch,fortigate,fortiswitch}', 'none'),
    ('No Telnet or HTTP for administrators (Fortinet)', false, '{"^set allowaccess .*\\b(telnet|http)\\b"}', true, '{fortigate,fortiswitch}', 'none'),
    ('Time servers are set (EdgeSwitch)', true, '{"sntp server *"}', false, '{edgeswitch}', 'none'),
    ('No Telnet (EdgeSwitch)', true, '{"no ip telnet server enable"}', false, '{edgeswitch}', 'none');
