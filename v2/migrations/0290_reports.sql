-- Sentinel 2, migration 0290: reports (phase 5, H1 to H4). What a report says
-- is JSON that the server writes (`sentinel_report::Document`), so that a
-- final one stays as it is, whatever happens to its hosts later. Developer
-- notes: v2/docs/dev/reports.md.

-- What new reports begin with, and the logo on all of them.
CREATE TABLE report_defaults (
    one            BOOLEAN PRIMARY KEY DEFAULT true CHECK (one),
    look           JSONB CHECK (jsonb_typeof(look) = 'object'),
    -- The parts of a report about one incident; NULL: those Sentinel comes with.
    incident_parts JSONB CHECK (jsonb_typeof(incident_parts) = 'array'),
    logo           BYTEA CHECK (length(logo) BETWEEN 1 AND 500000),
    logo_kind      TEXT CHECK (logo_kind IN ('png', 'jpeg')),
    CHECK ((logo IS NULL) = (logo_kind IS NULL))
);
INSERT INTO report_defaults DEFAULT VALUES;

-- Reports about a period that people put together, with their schedule.
CREATE TABLE report_setups (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name        TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 150),
    content     JSONB NOT NULL CHECK (jsonb_typeof(content) = 'object'),
    -- The folders it is about, with everything below; NULL: everything. Who
    -- may not see all of them does not see the report.
    folders     BIGINT[],
    owner_id    BIGINT REFERENCES users (id) ON DELETE SET NULL,
    owner       TEXT NOT NULL,
    -- NULL: not on a schedule.
    next_at     TIMESTAMPTZ,
    last_at     TIMESTAMPTZ,
    -- Why the last run made no report.
    last_error  TEXT CHECK (length(last_error) <= 500),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX report_setups_name ON report_setups (lower(name));
CREATE INDEX report_setups_next ON report_setups (next_at) WHERE next_at IS NOT NULL;

CREATE TABLE reports (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    setup_id    BIGINT REFERENCES report_setups (id) ON DELETE SET NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('incident', 'period')),
    title       TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 150),
    -- The time it is about, in words.
    covers      TEXT NOT NULL,
    folders     BIGINT[],
    -- What it is made from: its parts, look, time and what counts.
    basis       JSONB NOT NULL CHECK (jsonb_typeof(basis) = 'object'),
    -- What people wrote, by part.
    words       JSONB NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(words) = 'object'),
    -- As it was made final; NULL: a draft, whose facts are read every time.
    paper       JSONB CHECK (jsonb_typeof(paper) = 'object'),
    version     INT NOT NULL DEFAULT 1 CHECK (version >= 1),
    made_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    made_by_id  BIGINT,
    -- NULL: made on its schedule.
    made_by     TEXT,
    final_at    TIMESTAMPTZ,
    sent_at     TIMESTAMPTZ,
    -- It goes to the people of its setup once somebody makes it final.
    send_after  BOOLEAN NOT NULL DEFAULT false,
    CHECK ((paper IS NULL) = (final_at IS NULL))
);
CREATE INDEX reports_made ON reports (made_at DESC);
CREATE INDEX reports_setup ON reports (setup_id) WHERE setup_id IS NOT NULL;

-- The versions before the one in `reports`.
CREATE TABLE report_versions (
    report_id BIGINT NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    version   INT NOT NULL,
    paper     JSONB NOT NULL CHECK (jsonb_typeof(paper) = 'object'),
    final_at  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (report_id, version)
);

-- The problems a report about an incident is made from.
CREATE TABLE report_problems (
    report_id  BIGINT NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    problem_id BIGINT NOT NULL REFERENCES problems (id) ON DELETE CASCADE,
    PRIMARY KEY (report_id, problem_id)
);
CREATE INDEX report_problems_problem ON report_problems (problem_id);

-- What a person says a problem came from; reports about a period count them.
CREATE TABLE problem_causes (
    problem_id BIGINT PRIMARY KEY REFERENCES problems (id) ON DELETE CASCADE,
    cause      TEXT NOT NULL CHECK (cause IN ('provider', 'power', 'cable', 'equipment', 'software', 'change',
                                              'capacity', 'security', 'outside', 'other'))
);

CREATE TABLE follow_ups (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- They stay when their report is deleted.
    report_id  BIGINT REFERENCES reports (id) ON DELETE SET NULL,
    folders    BIGINT[],
    text       TEXT NOT NULL CHECK (length(text) BETWEEN 1 AND 500),
    owner      TEXT NOT NULL DEFAULT '' CHECK (length(owner) <= 150),
    due        DATE,
    ticket     TEXT NOT NULL DEFAULT '' CHECK (length(ticket) <= 100),
    done_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX follow_ups_report ON follow_ups (report_id);

-- Emails with a report, one for each person, until the mail server has them.
CREATE TABLE report_mails (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    report_id  BIGINT NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    address    TEXT NOT NULL CHECK (length(address) BETWEEN 1 AND 254),
    note       TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 2000),
    -- pdf, docx; none: only says that a draft waits.
    formats    TEXT[] NOT NULL DEFAULT '{}' CHECK (formats <@ '{pdf,docx}'::text[]),
    state      TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'sent', 'failed')),
    attempts   INT NOT NULL DEFAULT 0,
    -- When to try (again); while one is on its way, when to give up on it.
    due_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    answer     TEXT CHECK (length(answer) <= 500),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX report_mails_due ON report_mails (due_at) WHERE state = 'queued';
CREATE INDEX report_mails_report ON report_mails (report_id);
