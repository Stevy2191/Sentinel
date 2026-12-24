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
| `open` | Opens a ticket, filed under one contact (`contact_email`) |
| `get` | Reads it: status, who has it |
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
- `statusType` says what a renamed status means. The names Sentinel sets
  are in the settings (`open_status`, `closed_status`).
- Descriptions and resolutions are HTML at Zoho. The text comes partly
  from devices, so the module escapes everything and adds only line breaks
  and the link to the problem. Comments are sent as plain text.

## Tests

`tests/zoho.rs` plays Zoho's servers locally. The request and field names come
from Zoho's documentation; they have not been checked against a real desk yet.
In particular check the scopes, `agents?departmentIds=` and that a contact is
made from `contact` when none exists.

## Not here yet

Settings and their page, the action step that opens a ticket, keeping the
ticket up to date, and what comes back from the desk.
