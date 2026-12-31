# People's own Overview pages

The Overview is Sentinel's own page, or one that people put together from
boxes. How to use it: `v2/help/overview-pages.md`.

## Parts

| Part | Where |
| --- | --- |
| Table `overview_pages`: name, owner, shared or not, boxes as JSON | `migrations/0250_overview_pages.sql`, `sentinel-store/src/overview_pages.rs` |
| `GET, POST /overview/pages`, `PUT, DELETE /overview/pages/{id}` | `sentinel-server/src/api/overview_pages.rs` |
| Numbers for the boxes: `GET /overview/boxes` | `api/overview_boxes.rs`, `sentinel-store/src/overview_boxes.rs` |
| How close a check is to its limit | `sentinel-server/src/near.rs` |
| Which page is open: preference `overview_page` | `accounts/preferences.rs` |
| Web: choosing and changing pages | `pages/Overview.tsx`, `overview/custom/` |

## The pages

- A box is `{show, style, x, y, w, h}`, on a grid of 12 columns with rows of
  64 pixels, plus `text` (a note) or `graph` (a saved graph).
- The server checks sizes and counts (20 pages a person, 40 boxes a page), not
  what `show` and `style` are called: the web app owns that list. It says so
  in a box it does not know, for instance after going back to an older version.
- A page belongs to who made it. Others can open a shared one and copy it.
  Only the owner changes or deletes it. It goes with the account.
- A page holds no numbers, only what to show. Each box asks as the person who
  looks, so sharing a page shows nobody a host they may not see.
- Whoever has a deleted page open gets the standard one; the preference is
  only a wish.

## The numbers

`GET /overview/boxes?hosts=…&services=…&folder_id=…` takes the parts that the
boxes on the page need and sends each once, however many boxes use it:

| Part | What |
| --- | --- |
| `counts` | States in all, by site and by kind |
| `names` | The worst 50, with the total |
| `day`, `week` | How many were in trouble at a time: 48 half hours, 168 hours. From `state_changes`, so it counts what was wrong then |
| `limits` | The checks closest to where they warn |
| `map` | A letter for every host or service, by site: 0 to 9 is how close it is to a limit, other letters are states |

They count hosts and services the way `GET /overview` does (`IN_REACH`,
`counted_services`, `counted_host` in `store/overview.rs`). Change those, and
both change.

A bad result that is still being confirmed (`state_type` is `soft`) does not
count: `CONFIRMED` in `store/status.rs` gives the state from before it, and
since when. The Overview, the boxes, the sites, the surveillance page and the
maps all read it, so they agree with the list of problems. The lists of hosts
and services show the last result.

With 396 hosts and 1,196 services all parts together took 0.25 s in a debug
build, so nothing is cached.

## The web side

- `boxes.ts` is the list of topics and styles. A new style: add it there, with
  the part it needs, and draw it in `Ways.tsx` (hosts and services) or
  `Others.tsx`. "Add a box" shows it by itself.
- `grid.ts` has the rules of the grid, without React: no overlaps, no empty
  row above a box, and what is moved pushes the others away.
- `EditGrid.tsx` uses pointer events with capture, not HTML drag and drop, so
  that the box itself follows the pointer. The dashed place is where it goes
  when it is let go. The arrow keys use the same functions.
- Pages are changed on a computer only. On a phone the boxes are below each
  other in the order of the grid, as high as what is in them.
