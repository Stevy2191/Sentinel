# Problems and what people do with them (developer notes, phase 2 B)

Code: `migrations/0031_problem_timeline.sql`,
`crates/sentinel-store/src/{problems,problem_list,comments}.rs`,
`crates/sentinel-server/src/problems.rs`, `api/problems.rs`. Tests:
`crates/sentinel-server/tests/problems.rs`. How problems open and close by
themselves is in [ingest.md](ingest.md) and [triggers.md](triggers.md).

## Two owners of one row

The check (or trigger) owns `severity`, `output`, `last_change_at` and
whether the problem is open. People own the rest, in columns the engine
never writes:

| Column | Meaning |
| --- | --- |
| `own_severity` | Severity set by hand. `shown_severity` (generated) is it, or else the check's; lists and alerts use `shown_severity` |
| `acked_*`, `ack_sticky`, `ack_stops_escalation` | Who has it. Sticky lasts until it closes |
| `suppressed_until` | Nobody is told until then |
| `ticket`, `ticket_url` | The service desk's: entered by a person, or by Sentinel for a ticket of its own ([ticketing.md](ticketing.md)) |
| `closed_by*` | Closed by hand by; NULL = recovered |

`problems::state_changed` runs after `update` when the check's state (not
only its text) changed: it ends a non-sticky acknowledgement and
`own_severity`, so a problem someone called minor cannot get worse
unnoticed.

## The timeline

`problem_events`: `kind`, `actor` (NULL = Sentinel), `text` and `detail`.
**The database writes `opened`, `severity` and `closed`** (trigger
`problems_log`), so no code path can forget them; the server writes what
people did, in the same transaction. A new kind needs a migration for the
CHECK. An event also announces the host on `sentinel_live`: everything
worth showing at once is an event, while a trigger's text, which changes
every 30 seconds, is not.

## Deleted hosts

Problems outlive their host (migration 0036). Before a host row goes, the
database closes its open problems ("Host deleted") and, if it ever had one,
keeps its id, name and folder in `deleted_hosts`. The view `problem_hosts` is
both together. **Looking back reads `problem_hosts`** (the problem list and
page, the 24 hour chart, messages that it is over); **what is live reads
`hosts`** (counts, states, noisiest). `Problem.host_deleted` tells the pages
not to link to it.

`problems.host_id` therefore has no foreign key; the trigger
`problems_need_host` refuses new problems for a host that is gone, with the
same error code. Ids are never used twice, so a new host of the same name
does not get the old problems. A folder that is deleted hands its deleted
hosts to the folder above.

## The API

- `GET /problems`: filters, `sort`, paging, `total`, and `severities`
  (matches per severity without the severity filter). `problems.csv` takes
  the same. The page is cut first (`WITH page`), then the per-row counts
  are made for its rows only.
- `GET /problems/{id}` and `/events`.
- `POST /problems/actions` `{ids, action, note, ...}`: one action on up to
  500 problems. What does not apply is in `skipped` with a reason; 404 or
  403 only when nothing could be done for that reason. One audit entry
  (`problem.<action>`) per request; who did what to each problem is its
  timeline.
- `GET/POST /hosts/{id}/comments`, `DELETE /comments/{id}`: notes on a host
  or service.

Everyone who sees the host sees its problems. Acting needs `problems.act`
on the host.

## The pages

`web/src/pages/Problems.tsx` and `web/src/problems/`. The list hides
suppressed problems and symptoms until asked, and so do the counts in the top
bar, the menu and TV mode (`useOpenCounts`). The counts also leave out what is in downtime, and what is
over but needs a fix note ([ticketing.md](ticketing.md)); the list has both
(`state=unfinished`).

`ProblemDetail.tsx` is one layout for every problem. `eventTitle` words the
timeline; a kind it does not know shows its own name, so a new kind works
before the page knows it. `CheckGraphs` takes `trouble` to color the time it
lasted, and starts at the shortest span that shows the beginning
(`graphHours`). The Status card says who is told next
(`problems/alerts.ts`).

## The Overview

`GET /overview` (`store/overview.rs`, `api/overview.rs`) has every figure of
the page except the list of problems, for the folders in scope. Availability
is worked out per host with multiranges: watched is the last 30 days since
the host was added, less its downtime and pauses (`uptime::seen`, which the
Hosts list uses too); down is what its own problems cover
of that. A host behind one that is down is not down. With
`check_mode = 'none'` its `TELLS_UP` services stand in: down is their problems
without a root cause, less the time `state_changes` says they were not
critical. The page works out "Not counted" from the totals. The groups are summed
in Rust, because categories are inherited tags. The dots over the
bars are the messages that were sent, without tests; a digest is one. Active problems
leaves out symptoms and what is in downtime. Business services join the
top line in phase 8.

Planned downtime puts `GET /downtimes` (`single=true`) and the next time of
each series together (`ahead` in `downtime/series.ts`). Recently fixed is
`GET /problems?state=closed&sort=closed&dir=desc` without symptoms and
without what began in downtime; `fix` is the newest comment with
`fixed: true`. Both take `folder_id`, as everything on the page does.

The chart (`overview::trend`) takes the time in downtime out of each problem,
its own or its cause's (`root_id`), and counts it in a step when some is left.

The totals count every host and service once, so the parts add up. `downtime`
wins over the check's own state; `affected` is a check that is not well while
its cause (`cause_of`) is in downtime. Hosts with `check_mode = 'none'` are `ok`
or `trouble` as their services are. The top line (`overview/figures.ts`) turns
red or yellow only for what is left.

`trouble` in the answer names the worst three behind each total
(`overview::troubled`, `overview/InShort.tsx`), by the same rules, so what the
totals leave out is not named either. `acknowledged` counts checks of which
every open problem, or the problem that causes it, is acknowledged; the
services of a host that is down go with the host. The Active problems card
renders nothing when there are none.

## Closing by hand

Only a trigger's problem, and only with `triggers.manual_close`: a check's
problem would open again at its next result. Closing sets
`trigger_state.dismissed`; the evaluator then opens nothing until the
expression was false once.

## Surveillance

`GET /surveillance` (`api/surveillance.rs`, `overview::health`) sums hosts up
per site and category, and servers by role. A host is as bad as the worst of
its own check and its services; what is in downtime does not count. The page
is `surveillance/Board.tsx`, inside the shell (`pages/Dashboards.tsx`) and
alone (`pages/Tv.tsx`, `/tv`). TV mode sizes the root font to the screen, and
asks every minute, which also keeps its session from idling out.
