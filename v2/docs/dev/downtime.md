# Scheduled downtime (developer notes, phase 2 C1 and C2)

Code: `migrations/0032_downtime.sql`, `0045_recurring_downtime.sql`,
`crates/sentinel-store/src/downtimes.rs`, `downtime_series.rs`,
`crates/sentinel-server/src/downtime.rs`, `downtime/series.rs`, `api/downtimes.rs`. Tests:
`crates/sentinel-server/tests/downtime.rs`. User-facing:
`v2/help/downtime.md`.

## Three tables

| Table | Holds |
| --- | --- |
| `downtimes` | When, why and who; `ended_at` when ended early (before `starts_at`: canceled) |
| `downtime_targets` | What people picked: hosts, services, folders, tags, host groups, each with its name at the time. No foreign keys, so history survives a deletion |
| `downtime_hosts` | What that comes down to: one row per host (`service` `''`, all its services) or service, with the times it held **for that one** |

`refresh` matches live downtimes against the inventory, on every change and
every 15 s: a host that joins a folder, tag or group gets a row from now, one
that leaves gets its row ended now. So `downtime_hosts` is the truth for
"was this in downtime at that time", also for reports (leave out exactly
those times). Everything asks through the SQL function `downtime_at(host,
service, time)`.

## Nobody is told

`telling::settle` ([one outage, one alert](one-outage-one-alert.md)) lets go
of no problem whose host or service is in downtime, and does once that is
over (#23). It runs every 15 s and when a downtime is changed or ended, so
it does not wait for the next check, which can be 12 hours away.

A problem that was announced before the downtime began stays so; alerts must
look at `downtime_at` before repeating or escalating it (D5).

`problems.downtime_id` is the downtime a problem opened in. The database
fills it in (`problems_downtime_mark`), and the timeline's `opened` entry
has it as `detail.downtime`.

## Downtime that comes back

`downtime_series` holds the pattern: daily, weekly on some days, or monthly
on a weekday ("2nd Tuesday", "last Sunday"), from and to a clock time, in a
time zone, between a first and an optional last day.
`downtime_series_targets` is like `downtime_targets`.

The rest of Sentinel knows nothing about it, because a series only **makes
ordinary `downtimes` rows**, 7 days ahead (`downtime_series::AHEAD`), in the
same 15 s pass as `refresh`. `downtimes.series_id` and `series_day` say
where one came from; together they are unique, so a day is never made twice.

- `downtime_series_days(series, from, to)` in the database is the only place
  that works out days and moments. The clock time is what counts: 22:00
  stays 22:00 when daylight saving changes. A time that the clock skips that
  day moves on by the skipped hour, and a downtime with nothing left is left
  out; a time that comes twice covers both.
- **Changing** a series removes the coming rows and makes them again. One
  that goes on now stays as it is.
- **Skipping** a day (or ending a coming downtime from the list) leaves a
  canceled row, so the day is not made again, also after a change.
- **Ending** a series cancels what is to come; one that goes on now ends by
  itself or by hand.

`GET /downtimes/calendar` puts the rows, and days further ahead that have no
row yet (`id` is null), in one list. `GET /downtimes/summary` counts recent
downtimes, the problems that opened in them, and how many were still open at
the end (`told_after`). Lists take `single=true` to leave out what a series
has yet to come.

## Who may

Seeing one needs one of its hosts, or a folder it is for, in scope; targets
outside it are shown without a name. Planning, changing and ending needs
`problems.act` on **every** target:

- a host or service: on that host;
- a folder: everywhere, with the folder in scope (it also covers hosts that
  are yet to come);
- a tag or host group: every site, and `problems.act` everywhere (or, for a
  group, granted on that group).

The same goes for a series. Changes are audit entries
(`downtime.create`, `.update`, `.end`, and `downtime_series.create`,
`.update`, `.end`, `.skip`, `.unskip`).

## In the web app

`pages/Downtimes.tsx` is the list. `downtime/DowntimeForm.tsx` plans and
changes one, over the page or (in a wide window) beside the list; the host,
service and problem pages open it with targets filled in. `Targets.tsx`
chooses hosts, services, folders, tags and host groups.

A recurring downtime is one row in the list (`GET /downtimes/series`), put
before the server's rows by `split` in `downtime/series.ts`; for one host the
times themselves are listed instead. `SeriesDialog.tsx` shows its next times.
`pages/DowntimeCalendar.tsx` is the month; days are those of the page's time
zone. A time without an `id` is not made yet, and opens its series.
