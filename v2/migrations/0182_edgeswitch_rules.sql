-- Sentinel 2, migration 0182: two rules of 0171 that were wrong for a real
-- EdgeSwitch. It leaves out of its configuration what is as it came: Telnet
-- off (since firmware 1.7.4), and the time client on with Ubiquiti's servers.
-- So a good switch has no line about either, and the rules look for the line
-- that says otherwise. Developer notes: v2/docs/dev/config-backup.md.

-- Only where the rule still is as Sentinel made it. What happens when a device
-- breaks it, its host groups and whether it is on stay. The new revision has
-- every device checked again.
UPDATE config_rules
SET must = false, lines = '{"ip telnet server enable"}', revision = revision + 1, updated_at = now()
WHERE name = 'No Telnet (EdgeSwitch)' AND must AND NOT regex
  AND lines = '{"no ip telnet server enable"}' AND systems = '{edgeswitch}';

UPDATE config_rules
SET must = false, lines = '{"no sntp client mode*"}', revision = revision + 1, updated_at = now()
WHERE name = 'Time servers are set (EdgeSwitch)' AND must AND NOT regex
  AND lines = '{"sntp server *"}' AND systems = '{edgeswitch}';
