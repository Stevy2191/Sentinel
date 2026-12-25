# The network map

Crate `sentinel-map`: from devices and the cables between them to a drawing
in pixels. It has no database, no network and no clock. The browser draws
what comes out and decides nothing about places, so everyone sees the same
map.

The promises the map makes are in
[the phase 4 plan](../plans/phase-4-discovery-map.md#the-network-map-what-rock-solid-means).

## Steps

| Step | Module | What it decides |
| --- | --- | --- |
| Plan | `plan` | The row (tier) of each device, what is folded into "+ N more", and one line for all cables between two boxes |
| Place | `place` | A slot for each box: a row, and a column counted in halves, so that a switch can stand in the middle above two others |
| Keep | `keep` | What the map remembers, and a free slot for everything new |
| Page | `layout` | Which frames stand next to each other. Several shapes are tried; the one that is largest on a screen wins, and rows are only taken apart for a clear gain |
| Lines | `route` | The way of every line, and the room for its words |
| Check | `check` | Whether the result keeps promises 1 to 3 |

`layout(network, places, options, now)` does all of it, and returns the
drawing and the places for the next time. When `check` finds a fault, or no
way was found for a line, everything is laid out again; and when that has a
fault too, it returns `plain()`: a grid of boxes per site, without lines and
with `plain: true`.

## Why nothing can overlap

- Two boxes never get the same slot, and a slot is wider than its box.
- The page is a stack of rows with a **channel** above each and one below the
  last. A line runs sideways only in a channel, on a **track** of its own
  when it would meet another there.
- A line goes up or down at one x: from a box, or past a row where nothing
  stands. No two lines take the same x in a row. From outside, a band of
  frames is passed at one go, between two frames.
- In a channel, one line can come from above at the same x at which another
  leaves below. Then the first has to turn higher up (`meetings`). When lines
  wait for each other in a circle, one of them moves (`untangle`).
- Channels get as high as their tracks and words need, at the very end. So
  there is always room.
- Every x is a multiple of 8.

## How things stay where they are

`Places` is everything a map remembers. It is stored as JSON and handed in
again. The first drawing is made from it as well, so the same places always
give the same drawing, to the pixel.

- **A box has a slot inside its frame**, so a frame can move without touching
  what is in it. Frames keep their band and their order.
- **A new device** gets the best free slot: below what it hangs from, in a
  line with those beside it, in a place where nothing has to grow. When more
  than half of a frame is new, it is laid out again.
- **A removed device's** slot is held for 7 days. Nobody else moves, also not
  after that: a frame never gets smaller, and a row that was used once stays.
- **The space above each row** keeps its height. When more lines come, they
  first move closer together, and words give way, before anything moves. A
  new layout leaves room for one more line everywhere.
- **Trunks stay trunks**, and the site that all others hang from (`hub`) stays
  that, whatever is added elsewhere.
- **What may still move:** a frame that is full grows, and what is next to it
  or below goes along, in the same order. A box that needs to be wider for
  its lines pushes what is to its right. Rows of "Not linked" go when the last
  device in them has a link.
- **Pins, notes and zones** are slots as well. `pin`, `note` and `zone` take
  the nearest free slot when the wanted one is taken. New devices never end up
  in a zone by themselves.
- **`tidy()`** forgets all but pins, notes, zones and the boxes in them. Undo
  is to store the old `Places` again.

`tests/stay.rs` makes changes one after another and looks at every pixel.

## Rules worth knowing

- **Names are not in the input.** A new name can never move anything.
- **Everything is sorted by id first**, so the order of the data does not
  matter. Never iterate over a hash map here.
- **Rows:** what the Role tag says, else the kind, else the distance from the
  edge. Without anything known, the way to other sites is on top, or the
  device with the most cables.
- **What all sites share** (the internet in no site, and the upper rows when
  only one site has any) stands above the frames, without one.
- **Trunks:** more than 3 lines from a box to the next rows share the way, and
  so do all lines to access switches. Standby lines never share one with the
  others.
- **Words:** a line gets room for them right above the box it leads to, except
  to access switches. The room is the same whatever the words are.

## The checker

`check` shares no code with the layout and looks only at the numbers that
will be drawn. `tests/checker.rs` puts faults in on purpose and expects each
to be found. When you add something to `Drawing`, teach the checker about it
first.

## Trying it

```
cargo test -p sentinel-map                              # hard networks and 300 random ones
MAP_RUNS=10000 cargo test --release -p sentinel-map     # before a change of the layout goes in
cargo run --release -p sentinel-map --example drawings -- /tmp/maps          # look at the hard ones, and at one after changes
cargo run --release -p sentinel-map --example drawings -- /tmp/maps 711 23   # or at random ones by number
```

Never put the map of a real network into the repo, not even without names.

## In the server

`sentinel_server::maps` decides what is on a map, `sentinel_store::maps`
(table `maps`, migration 0100) keeps the places and the drawing, and
`api/maps.rs` puts names, states and traffic to it.

| Request | What it does |
| --- | --- |
| `GET /api/v2/maps` | The folders with a map: sites, folders with several sites, and the highest one the caller can see |
| `GET /api/v2/maps/{folder}` | The drawing, and the devices, links and sites on it. `access`, `access_points`, `servers` and `fold` say what to show; each combination has places of its own |
| `POST /api/v2/maps/{folder}/tidy` | A new layout for all but what is pinned. Needs `inventory.edit` everywhere, as a map is the same for all |
| `DELETE /api/v2/maps/{folder}/tidy` | Back to the places from before |

- **On the map:** hosts whose Role is core, distribution, access, router or
  firewall, and those added as a network device without a role. Access points
  and servers when asked for; otherwise the switch they are on says how many
  there are.
- **Lines:** the links of [`connections`](connections.md), and one to the internet
  for each port with the role `wan`.
- **Own sites only.** A link to a network device outside the folder ends at one
  box, `ELSEWHERE` (-2), whoever looks. Neither its name nor its port is
  sent. The internet is -1.
- **Drawn only when the network changed.** `signature` is a hash of the
  devices, sites and links. As long as it is the same, the stored drawing is
  used; states and traffic never change it. Raise `DRAWING` when the layout
  code draws the same places in another way.
- **Out of the way:** a drawing is made on a blocking thread, one at a time per
  folder, and given up after 10 seconds. Then, or when the checker finds a
  fault twice, the map is a grid of boxes, System health says so, the places
  stay as they were, and it is tried again after ten minutes.
- **Kept up to date:** maps that someone opened in the last 90 days are
  brought up to date every minute, so changes come one at a time.

States come from the checks, traffic from the last reading of each port
(`device_values`). Both ends of a link count the same traffic; the newer
reading is shown.

## The page

`web/src/map/` with `pages/NetworkMap.tsx`. It draws the numbers of the
drawing as SVG and never moves anything.

- `map.ts` says how boxes and lines look, without React, so it has the tests.
  What is down comes first, then the color that was asked for. A reading older
  than 15 minutes counts as none, and links that were only worked out are
  dotted.
- **Trunks:** the lines of a trunk are drawn together, the worst last, so the
  part they share has its color.
- **Three levels of detail** (`Picture.tsx`): everything from a scale of 0.65,
  names only from 0.5, and below that each site as one box. Words grow in the
  drawing as you zoom out, up to the room they have, so that they stay
  readable. `Drawn` is memoized: moving the map draws nothing anew.
- **Fresh:** the query has the `LIVE` meta, so a changed state loads the map
  again, and it loads once a minute for the traffic. When that fails, the map
  turns gray and says since when.
- What someone chose to see is kept in their browser (`use-map-view.ts`).
  `?folder=` and `?host=` in the address open a map and choose a device.

## Not here yet

- The organization view (C4), editing by hand (D3), standby links and pairs
  from the redundancy groups.
