# Ticketing (developer notes)

`sentinel-tickets` talks to ticketing systems. Zoho Desk is the first. The
types in `lib.rs` (`NewTicket`, `Route`, `Ticket`, `State`) fit any desk;
only a desk's own module knows its API, so a second desk is a second module.
Requests go through `sentinel_notify::Outbound`, with its limits and its
rules on secrets ([alert-channels.md](alert-channels.md)).

## Zoho Desk

**Signing in.** The administrator makes a *Self Client* in Zoho's API
console, asks it for a code with the scopes in `zoho::SCOPES`, and gives
Sentinel the client ID, the client secret and the code. `zoho::connect`
trades the code (it works once, for minutes) for a refresh token, which
lasts until it is revoked. Store it sealed. The server never needs to be
reachable from Zoho for this.

**Access tokens** last an hour. `ZohoDesk` fetches one when needed and keeps
it in memory, so keep one `ZohoDesk` per connection: Zoho gives out only ten
per ten minutes. A 401 gets one new token and one more try.

**Data centers** are separate worlds: a client made in one is unknown in the
others.

| Call | Does |
| --- | --- |
| `organizations`, `departments`, `agents` | Lists for the settings page |
| `used_fields` | The fields people fill in on tickets, and with what, for the settings page |
| `open` | Opens a ticket, filed under one contact (`contact_email`) |
| `get`, `read` | Reads it: status, who has it, how many comments; `read` also gives the resolution |
| `comments` | The newest 100 comments as plain text, oldest first |
| `check` | Gets an access token, to tell a lost sign-in from a bad ticket |
| `comment` | Adds an internal comment |
| `change` | Priority, assignee, resolution, open or closed; any mix in one request |
| `opened_since` | Tickets with an exact subject opened in a time range |

- **Closing and the Resolution field are separate.** `Change` can close, fill
  the resolution and leave the ticket open, or do both.
- Closing never emails the contact.
- **Opening is not repeatable.** When `open` fails with `maybe_done`, the
  ticket may exist. Look with `opened_since` (search runs up to a minute or so
  behind) and leave out tickets that belong to other problems, before
  trying again. The other calls are safe to repeat, except that `comment`
  can then show twice.
- **Fields and their values are learned from tickets** (`used_fields`): the
  newest 100 whole, then up to 400 more with only the fields in use. Zoho has
  lists of fields, layouts and dependencies too, but they need another scope
  (so everyone would have to connect again) and Zoho's documentation is
  unclear about which. Tickets have custom fields twice, by id in `cf` and by
  name in `customFields`; the two that always hold the same belong together.
  Only the layout most tickets have counts.
- Custom fields go into `cf` when a ticket is opened, `category`,
  `subCategory` and `classification` beside it. Nothing else can be set
  (`is_field`). Zoho takes some values that its lists do not have.
- Zoho's answers can be long (tickets come with their texts), so up to 8 MiB
  is read. One that is cut off is an error, never an empty list.
- `statusType` says what a renamed status means. The names Sentinel sets
  are in the settings (`open_status`, `closed_status`).
- **A resolution is plain text at Zoho**, with real line breaks. Tags in it
  are shown as they are. Reports are worded so that they also read well where
  the breaks are lost, such as in an export. Subjects and fields are text too.
- Descriptions are HTML. The text comes partly
  from devices, so the module escapes everything and adds only line breaks
  and the link to the problem. Comments are HTML too: Zoho shows a plain-text
  comment with `&quot;` for quotation marks. A link goes on its own line,
  or Zoho takes what follows it into the address.

## The server side

Code: `crates/sentinel-server/src/tickets/` (`mod.rs` the service and
settings, `text.rs` what tickets say, `work.rs` the worker),
`api/tickets.rs`, `crates/sentinel-store/src/tickets.rs`, migration 0055.
User-facing: `v2/help/zoho-desk.md`.

Settings need `settings.manage` and no limit to some sites (`alerts::may_manage`),
because the desk hears of problems everywhere.

**One ticket per problem.** `tickets::start` runs inside the transaction of
the alert step or of the action `open_ticket`. It makes the `tickets` row
(`new`), or takes the ticket of the same check from less than `reuse_hours`
ago, and queues a job. Nothing is sent there.

**The queue.** `ticket_jobs` holds `open`, `again` (it failed again) and
`event`. The database trigger `queue_ticket_event` adds an event in the
transaction that makes it. Events whose detail has the key `desk` came from
the desk and are skipped; every event the worker writes must have it, or it
would go round in circles. The worker does one job at a time, in order for
each ticket. Pauses and the day after which it gives up are those of
[webhooks](webhooks.md).

**Opening once.** Before each try the row gets `tried_from`. After a lost
answer or a 5xx, the next try waits 2 minutes and searches the department for
the subject first, leaving out tickets that Sentinel knows.
When Zoho refuses the person or a field (422), it is tried without what Zoho
named, or without all of them when it named none.

**When the problem is over** (`Round::over`): the ticket closes with a report
unless its worst severity is at least `wait_from` and no comment has
`fixed: true`. Then `waits` is set, and the fix closes it later. A resolution
that does not start with `text::REPORT` is a person's and stays.
The problem list has the newest problem of such a ticket with `needs_fix`,
until a fix is written, even if the desk has not heard of it yet
(`needs_fix!` in `problem_list.rs`).

**A ticket number that a person enters** (`problems::set_ticket`) takes the
place of Sentinel's own, which is then left alone. The number of its own
keeps the link, and a note given with it becomes a comment. After a wrong
number, `relink_ticket` (migration 0063) links the two again and queues the
events since then. It only takes a ticket that Sentinel had opened for that
problem, which the `ticket` events with `desk` tell.

**What comes back** is asked for, not sent: a webhook would need Sentinel to
be reachable from the internet. Each minute the worker reads the open ticket
it has not looked at for longest, if that was 5 minutes ago. That is at most
some 3,000 requests a day, whatever the number of tickets. Reading tickets
one by one is on purpose: Zoho's search by time of change leaves some out.
Comments that start with `text::SAYS` are Sentinel's own.

**In the timeline**, `ticket` events have `ticket`, `url` and `desk`, and
`closed` (closed there; with `report`: by Sentinel), `waits` (for the fix),
`linked` (by `relink_ticket`) or `failed` (the text says why; with `again`: it
is still being tried, said once, at the third try). Comments have
`fixed`, and `desk` when they came from there.

**A second desk** needs a value in the CHECK of `ticket_desks.kind`, a module
in `sentinel-tickets`, and an enum where `work.rs` uses `ZohoDesk`.

## Tests

`tests/zoho.rs` plays Zoho's servers locally. Against a real desk (December
2026) connecting, opening, assigning, commenting (in HTML), closing and `cf`
work. Still to be checked there: what Zoho answers when it refuses a value of
a field.

`crates/sentinel-server/tests/tickets.rs` runs the whole way against the same
kind of stand-in: routing, waiting for the fix, failing again, lost answers
and changes made at the desk.
