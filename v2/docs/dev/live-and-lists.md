# Live updates and lists (developer notes)

Code: `crates/sentinel-server/src/live.rs`, `api/{live,status,views}.rs`,
`crates/sentinel-store/src/{status,views}.rs`, migration 0025, and in
`v2/web/src`: `live/`, `list/`, `status/`. User-facing:
`v2/help/lists-and-live-updates.md`.

## Live updates

```
row changes -> trigger -> NOTIFY sentinel_live '<host id>'
            -> Live::listen gathers 1 s -> GET /api/v2/live (SSE) -> tab
            -> queries with `meta: LIVE` load again
```

- **Triggers announce, not code.** `sentinel_live_host()` runs on
  `check_status` (only when the state, soft/hard or service changed),
  `hosts` and `services`, so no writer can forget it. A table whose changes
  a live page shows gets the same trigger, passing the host's id.
- **A change carries host ids, no data.** The page asks for what it shows
  with its usual request, so permissions, paging and filters have one
  implementation. More than 500 hosts in a second, a lost database
  connection or a stream that fell behind becomes "all": reload.
- **One stream per tab** (#57), closed while the tab is hidden. Queries
  load at most every 2 s, never twice at once (`paced`). Without a stream
  they load every 30 s.
- **A check that finds the same announces nothing**, so with a stream the
  queries also load once a minute. Otherwise "Checked" and the numbers stay
  as old as the last change of state anywhere.
- **Scope.** People limited to sites hear only about hosts there. Session
  and scope are checked again every 60 s; the stream ends when the session
  does. At most 20 streams per user, 1,000 in all (429).
- On shutdown `Change::Closing` ends the streams; without it graceful
  shutdown would wait for them.

## After an update

An open tab keeps running the old web app. An update restarts the server and
so ends every stream; on each `ready` (and every 30 s without a stream)
`checkForUpdate` (`src/update/`) loads `/` and compares the hashed files it
asks for with those this tab was started from. Other files mean another web
app, so the top bar and TV mode offer a reload. Nothing reloads by itself: a
half-filled form would be lost. Only a page titled "Sentinel" counts, so a
proxy's error or sign-in page is no update.

The image holds only the new files, so an old tab gets a 404 for the code of
a page it has not opened yet. `lazyPage` (`src/app/lazy-page.ts`) catches
that, checks too, and `ErrorState` then offers the reload instead of "Try
again". Every lazy route goes through it: when a route's `lazy` fails, React
Router leaves the whole window empty. Code loaded elsewhere, such as Help,
is covered by Vite's `vite:preloadError`.

Sentinel 1 left a service worker in some browsers. It answered `/` from what it
had saved, except when a page was loaded, so the notice came back after every
reload. `web/public/sw.js` removes it: browsers ask for that file again when a
page is opened, and keep the old worker when it is missing. Never delete or
rename it, and never register a worker.

## Making a page live

To make a page live, give its query the meta:

```tsx
useQuery({ queryKey: [...], queryFn, placeholderData: keepPreviousData, meta: LIVE })
```

## Lists

`GET /status/hosts` and `/status/services` filter, sort and page in the
database and always return `total` (#51). The SQL is put together from fixed
pieces chosen by enums (`HostSort`, `ServiceSort`); every value is a bound
parameter. Column names from the request never reach it.

"State" combines three things into one word: disabled or paused (of the
host, then of the service), then `check_status`, else pending. The order in
`HOST_STATES` and `SERVICE_STATES` is worst first and is what `sort=state`
uses.

`tag` is resolved in Rust (`tags::hosts_with`), because a tag can come from
a folder; the SQL gets the host ids. A host row's `tags` come from
`tags::listed`, those set on the host itself first. `group` puts a group's rows together
and adds `group_total` to each row; with the usual order the group with the
worst row comes first. `/status/hosts.csv` and `services.csv` take the same
parameters, without paging. `crate::csv` quotes cells and defuses formulas:
outputs and names come from devices.

A host's `kind` ("Server", "Access switch") is its Role tag, or else what it
was added as (`tags::kinds`). SQL cannot work it out either, so every host's
kind is bound as two arrays (`status::HostKinds`), which sorting, `group=kind`
and `kind=` then use like a column. `/status/host-kinds` counts the hosts of
each kind, for the filter and for the number in the tab "All hosts".

`/status/hosts?day=true` adds each host's last 24 hours (`day`), for the
column **Last 24 h**; the page asks for it only while that column shows. The
server sends the stretches in which a host was not simply up
(`store/uptime.rs`, `last_day`), and `status/day.ts` makes a bar of each half
hour, on the clock's half hours. The percentage comes from the same SQL
(`uptime::seen`) as availability on the Overview, so the two agree.

In the web app:

| Piece | What |
| --- | --- |
| `useListState(filters, sorts)` | Filters, sort and page, kept in the address. The names are the API's parameter names |
| `listQuery(state)` | The same as the API's query string |
| `DataTable` | Fills its height, skeleton, errors, count, paging; cards on phones. Short lists that are all in the page use `ui/Table`, which does the same (`Column`'s `phone`) |
| `DataColumn`'s `phone`, `blank` | Where a column goes on a phone's card (heading, badge, line, small), and when it is left out |
| `FilterBar`, `ListSort` | The filter row; on a phone all but the search box is behind "Filters", with a choice for sorting |
| `useColumnWidths`, `ColumnEdge` (`src/ui`) | One line per value, and borders to drag: `DataTable`, `ui/Table` and the audit log have it. Widths are per browser, by the list's `label`, so a new meaning needs a new label. A cell that must not claim the room of its longest value has `[contain:inline-size]` and a `min-w-…` (Ack on Problems) |
| `ColumnPicker`, `useHiddenColumns` | Hidden columns, per browser. A list whose usual columns change gets a new name (`hosts-2`), or people keep the old ones |
| `SearchFilter`, `SelectFilter`, `SiteFilter`, `TagFilter` | The filter row |
| `DataTable`'s `groupOf`, `selection`, `actions` | Headings between rows, tick boxes, footer buttons |
| `DataTable`'s `compact` | Lower rows, and no footer while everything is on one page: for a page that shows the count elsewhere (Hosts) |
| `HostsTabs`, `HostFilterPanel`, `ViewList`, `ColumnBoxes` | The one row above the hosts: tabs in the title's place, all filters behind one button, and columns, saved views and the download under "View". `data-full` on a page takes some of the space around it (`Shell`) |
| `web/src/inventory/` | `useFolders`, `useTagGroups`, `SETTINGS` (names of inherited settings), `parseLabels`, `BulkEditDialog` |
| `pages/Problems.tsx`, `problems/` | The Problems list; its filters do not map one to one to the API's, see `problemQuery`. `ActionDialog` does every action, for one problem or many. `OpenCounts` is the count in the top bar and the page list |
| `SavedViews` | A view is the address's query string under a name. A new list page adds its name to `PAGES` in `api/views.rs` |
| `StateBadge`, `ServiceCounts` | States as icon, word and color (`status/states.ts`) |
| `HoverGraph` | The last 24 hours of a check beside whatever it wraps. One line per graph, so no series needs its own color |

The small graph's data is `GET /status/{hosts,services}/{id}/graph`: up to
two gauges, the ones people look at first (`check_series`).

## Demo states

No check runs in the demo server, so `web/e2e/demo-states.sql` writes states
and a day of measurements. `sql()` in `web/e2e/seed.ts` runs more SQL, which
is how the browser tests make a host go down.

## Not here yet

Host and service pages (where names will lead) come with E5 and E6. Views are personal;
sharing one is sending its address.

## Keyboard

`useKeys` (`app/keys.ts`) runs single-letter shortcuts, never while someone
types or a dialog is open. `DataTable` moves the focus between rows with
`j` and `k`; `focusedRow()` tells a page which one it is.
