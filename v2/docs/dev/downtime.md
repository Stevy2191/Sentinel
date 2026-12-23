# Scheduled downtime (developer notes, phase 2 C1)

Code: `migrations/0032_downtime.sql`,
`crates/sentinel-store/src/downtimes.rs`,
`crates/sentinel-server/src/downtime.rs`, `api/downtimes.rs`. Tests:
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

- **Checks:** `ingest::judge` sets `Input::suppressed`, the only place that
  does. The engine opens and closes problems as always, with `announced`
  false and `held` true.
- **Triggers** do not go through the engine; `evaluate_one` sets the same
  two flags.
- **Afterwards:** `downtimes::release` finds open problems that are still
  `held` with no downtime (and no flapping) and marks them announced (#23).
  It runs every 15 s and when a downtime is changed or ended, so it does not
  wait for the next check, which can be 12 hours away.

`announced` going from false to true is the moment to tell people. A problem
that was announced before the downtime began stays so; alerts must look at
`downtime_at` before repeating or escalating it (D5).

`problems.downtime_id` is the downtime a problem opened in. The database
fills it in (`problems_downtime_mark`), and the timeline's `opened` entry
has it as `detail.downtime`.

## Who may

Seeing one needs one of its hosts, or a folder it is for, in scope; targets
outside it are shown without a name. Planning, changing and ending needs
`problems.act` on **every** target:

- a host or service: on that host;
- a folder: everywhere, with the folder in scope (it also covers hosts that
  are yet to come);
- a tag or host group: every site, and `problems.act` everywhere (or, for a
  group, granted on that group).

Changes are audit entries (`downtime.create`, `.update`, `.end`).
