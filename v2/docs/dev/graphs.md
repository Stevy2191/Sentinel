# Graphs (developer notes, P3-H8)

Code: `src/api/graphs.rs`, `sentinel_store::graphs`, migration 0084. Tests:
`tests/graphs.rs`. Web: `web/src/graphs/`, `web/src/pages/Graphs.tsx`, tested
in `web/e2e/graphs.changes.spec.ts`. User-facing: `v2/help/graphs.md`.

A value is a gauge in `series`, named by its id everywhere: in the address of
the page, in saved graphs and in the API.

| Request | What |
| --- | --- |
| `GET /graphs/values?q=` | At most 50 values whose names have all the words. `host=` lists all of a host, `port=` those of one of its ports, `ids=` names those of a graph |
| `GET /graphs/data?ids=&from=&to=` | Up to 8 values between two moments, their lowest, average, highest and 95th percentile, and the problems and downtimes of their hosts |
| `GET, POST /graphs`, `PUT, DELETE /graphs/{id}` | Saved graphs: your own and the shared ones |

- `Resolution::for_span` decides how fine the points are; an old piece of time
  never asks for raw points, which are gone after 30 days. The 95th percentile
  always comes from the 5-minute averages, whatever is drawn.
- **Uneven points.** The ports of a device are read every 5 minutes, those that
  matter or have alerts at every check, and that changes when a port gets alerts.
  So a line breaks where a step is three times what is usual around it, not in the
  whole graph (`breaks`), sums keep a value between its readings (`filled`), and an
  average counts each 5 minutes the same.
- Values outside the caller's folders are left out of the answer without an
  error, so a shared graph shows each person what they may see.
- Sharing needs `inventory.edit`. The owner changes a graph, and whoever has
  `settings.manage` changes shared ones. A private graph goes with its owner
  (a trigger), a shared one stays.

## The page

- `readView` and `writeView` keep all of the page in its address: `graph=3`
  and what differs from the saved graph.
- On the left, `DeviceList` picks a host (`host=` in the address) and
  `BrowseList` lists what it measures in the groups of `browse.ts`: what people
  look for on a device, ports, checks, and the rest behind **More**. A new kind of
  value lands under More until its metric is added to `HEALTH`. A click shows an
  item alone, **+** adds it. With a host and no value, the page shows
  `GraphsTab`.
- `Chart` draws values with one unit on one axis. Values with another unit get
  a `Chart` of their own; there is never a second axis.
- The eight line colors are the tokens `s1` to `s8`, in that order, chosen so
  that color-blind people can tell neighbors apart on both themes. That is why
  a graph holds 8 values. `useColorPlaces` keeps a value's color when another
  one is removed.
- `together` puts readings of different hosts into the same time slots before
  adding them up.
- `defaultLayout` is the Graphs tab of a host. It works from what is measured,
  so a new kind of value shows up without a change here.
- The picture is made in the browser: `export.ts` copies the SVG with its
  computed styles and draws it on a canvas from a `data:` address, which the
  CSP allows.

Not built: layouts in device profiles, a graph on a dashboard (phase 9).
