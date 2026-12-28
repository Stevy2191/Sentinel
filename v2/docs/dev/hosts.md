# Hosts (developer notes)

Code: `crates/sentinel-server/src/hosts.rs` (service and checks),
endpoints in `src/api/hosts.rs`, store in
`crates/sentinel-store/src/hosts.rs`, Markdown in `src/markdown.rs`.
Schema: `migrations/0009_hosts.sql`. Tests:
`crates/sentinel-server/tests/hosts.rs`. User-facing: `v2/help/hosts.md`.

## Model

- **One host model** for switches, servers, UPSes, websites and so on.
  `hosts.kind` (migration 0028, `HostKind`) is the answer to "What do you
  want to monitor?" in Add host. It only decides what the host's page offers
  (`web/src/host/host-kinds.ts`), never what can be checked. `PUT` without
  it keeps it. What kind of *device* it is comes from tags (C3) and device
  profiles (phase 3). A new kind needs: a migration with a new `hosts_kind`
  check, `HostKind`, `host-kinds.ts` and a form in `web/src/add/whats.ts`.
- Every host lives in one folder (`hosts.folder_id`, `ON DELETE
  RESTRICT`). `Folders::delete` refuses a folder with hosts, and host
  create and move take `folders::lock_tree` so a folder cannot vanish
  under them.
- **Names** are unique without regard to case (`hosts_name` index), 1 to
  128 characters.
- **Addresses:** a primary `address`, up to 32 more in `addresses` (never
  the primary; duplicates dropped) and a `dns_name` (lower case, no
  trailing dot). sqlx reads `INET` as `IpNet`; the store keeps host
  routes and views show `.addr()`.
- **Check mode** (`icmp` default, `agent`, `tcp` with `check_port`, `none`)
  and **check target** (`address` or `dns_name`; by default the address if
  there is one). ICMP and TCP need the chosen target; the database checks
  this too (`hosts_check_target`, `hosts_tcp_port`). The scheduler reads these
  columns ([scheduler.md](scheduler.md)); `agent` hosts wait for the
  agent (phase 5). Changing it to `none` (`Hosts::update`) closes the host
  check's open problem and those of triggers that read its values
  (`triggers::problems_of_host_check`) with "Host check removed", and
  deletes its `check_status` row; state changes, closed problems and
  measured values stay. Migration 0029 closed the own problem and deleted the row for
  hosts changed before that.
- **Notes and links:** notes are Markdown up to 20,000 characters, shown
  through `markdown::render` (raw HTML becomes text, then `ammonia`; links
  only http, https and mailto). Views carry both `notes` and `notes_html`;
  folders got `notes_html` too. Links are `[{title, url}]` in a JSONB
  column, at most 20, `http`/`https` only; an empty title becomes the
  address's host name.

## State

`state` is `enabled`, `disabled` (not checked) or `paused`, with
`state_note` (why, at most 500 characters; cleared on enable) and
`state_since`. `host_pauses` keeps every paused period (one open period
per host, by a partial unique index): entering `paused` opens one, leaving
it closes it. Availability reports leave these periods out (#30).
Setting the state a host is already in only changes the note.

Pausing or disabling closes the host's open problems with a note ("Host
paused: <note>") and deletes its `check_status` rows, in the same
transaction as `Hosts::set_state` (#30); re-enabled checks start at
PENDING. The ingest pipeline drops results for hosts that are not enabled
(see `ingest.md`). The scheduler (D4) skips disabled and paused hosts.

## Settings

`host_settings` is the host layer of the resolver. `Hosts::effective_settings`
uses `rules::Evaluator` (host, rules, folder chain; see `rules.md`);
`set_here` means "overridden on this host". `HostView.web_link` is the
resolved `web.link` setting (see `rules.md`). Values go through the
same checks as folder settings (`folders::check_setting`).

## API

| Endpoint | |
| --- | --- |
| `GET /hosts` | by name; `?folder_id=` (with subfolders unless `subfolders=false`), `?q=` (name, DNS name, addresses), `?state=` |
| `POST /hosts` | `folder_id` (default 1) plus the fields |
| `GET`, `PUT`, `DELETE /hosts/{id}` | `PUT` replaces the fields, not folder or state |
| `POST /hosts/{id}/move` | `{folder_id}` |
| `POST /hosts/{id}/state` | `{state, note}` |
| `GET /hosts/{id}/pauses` | paused periods, newest first |
| `GET /hosts/{id}/settings` | every inherited setting: value, source, `set_here` |
| `PUT`, `DELETE /hosts/{id}/settings/{key}` | override, or inherit again |
| `POST /hosts/{id}/clone` | Clone host (see `bulk-edit.md`) |
| `POST /hosts/bulk/preview`, `/bulk/apply` | bulk edit with preview (see `bulk-edit.md`) |

The list is not paged: about 800 hosts is the target. Add paging and
server-side filtering in SQL when the list page needs it.

Every write calls `record_change`: object `host` (the `HostView` before
and after; state changes included) or `host_setting` (`"<host>:<key>"`).
All endpoints take `Caller`; changes need `inventory.edit`, and every
`Hosts` method takes the caller's `Scope` (hosts outside it are 404). See
`roles.md`.
