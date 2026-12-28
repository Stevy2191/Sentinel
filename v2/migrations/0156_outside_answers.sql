-- Sentinel 2, migration 0156: web pages of outside services may refuse a
-- program (phase 4, F9). Outlook answers Sentinel with 417 although it
-- works. New ones get these good answers in api/outside.rs; this gives them
-- to those that were added from the built-in list and never changed.
-- Developer notes: v2/docs/dev/outside-services.md.

UPDATE services s
    SET params = s.params || '{"status_codes": "200-399,401,403,405,406,417,429"}'
    FROM outside_services o
    WHERE o.host_id = s.host_id AND s.kind = 'http'
      AND s.params IN (
        '{"url": "https://www.atlassian.com/"}', '{"url": "https://aws.amazon.com/"}',
        '{"url": "https://portal.azure.com/"}', '{"url": "https://www.cloudflare.com/"}',
        '{"url": "https://www.dropbox.com/"}', '{"url": "https://duo.com/"}',
        '{"url": "https://github.com/"}', '{"url": "https://mail.google.com/"}',
        '{"url": "https://outlook.office.com/"}', '{"url": "https://teams.microsoft.com/"}',
        '{"url": "https://login.microsoftonline.com/"}', '{"url": "https://www.okta.com/"}',
        '{"url": "https://slack.com/"}', '{"url": "https://www.twilio.com/"}',
        '{"url": "https://www.webex.com/"}', '{"url": "https://www.zoho.com/"}',
        '{"url": "https://zoom.us/"}');
