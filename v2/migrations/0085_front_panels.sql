-- Sentinel 2, migration 0085: front panels people put right (phase 3, H5).
--
-- How the ports of a device model are drawn, where Sentinel's own rules get
-- it wrong. It holds for every device of the model. Developer notes:
-- v2/docs/dev/front-panels.md.

CREATE TABLE front_panels (
    -- As it is compared: upper case, one space between words.
    model_key   TEXT PRIMARY KEY
                CHECK (length(model_key) BETWEEN 1 AND 200 AND model_key = upper(btrim(model_key)) AND model_key !~ '[[:cntrl:]]'),
    -- As the device says it.
    model       TEXT NOT NULL,
    -- From left to right: [{"first": 1, "last": 24, "kind": "rj45", "rows": 2, "across": false}, ...]
    groups      JSONB NOT NULL CHECK (jsonb_typeof(groups) = 'array'),
    -- Who saved it last, as they were called then.
    saved_by    TEXT NOT NULL,
    saved_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
