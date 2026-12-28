# Time periods and user groups (developer notes, phase 2 A3 and A4)

Code: `migrations/0034_time_periods_user_groups.sql`,
`crates/sentinel-store/src/{time_periods,user_groups}.rs`,
`crates/sentinel-server/src/{time_periods,user_groups}.rs` and the same
under `api/`. Tests:
`crates/sentinel-server/tests/time_periods_user_groups.rs`. User-facing:
`v2/help/time-periods.md`, `v2/help/user-groups.md`.

## Time periods

`in_time_period(id, time)` answers whether a time is in a period. It is a
SQL function because PostgreSQL knows time zones and the container has no
time zone files of its own; from Rust use `time_periods::contains`.

- `hours` and `dates` are JSON, in the shape of the API; `check` in the
  server is the only writer. They are always replaced as a whole.
- Everything is compared in local time, so 8:00 stays 8:00 through daylight
  saving time. Yesterday's hours are looked at too, as they can go past
  midnight.
- `outside_of` is "every time not in that one" (After hours). It points at
  a period with hours of its own, never at another `outside_of`, so there
  are no circles.
- No time zone means the top folder's (`folder_settings` of folder 1), then
  UTC.
- Built-in ones are known by `built_in`, never by name: people rename them.
- A period that does not exist counts as always: rather a needless alert
  than none.

## User groups

Who alerts go to together. They give no access; that is what roles are for.
Reading them needs `users.manage` or `settings.manage`, as the alert rules
name them. Accounts that are turned off stay members; whoever sends must
skip them.

## In use

Tables that point at a period or a group use `ON DELETE RESTRICT`; deleting
one that is in use then answers 409 by itself
(`StoreError::foreign_key_violation`).

## In the web app

`settings/TimePeriods.tsx` (a card on Settings) and `PeriodDialog.tsx`;
`users/UserGroupsTab.tsx` (a tab of Users and roles). The dialog of a card
on Settings goes through a portal and stops its submit event, or it would
save the page.
