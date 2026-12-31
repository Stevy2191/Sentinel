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
- **By hand:** `layout_by_hand` takes a list of `Put`s (a pin, a note or a zone)
  in the order in which people made them, and `Places` remembers which it has
  (`by_hand`). What is not in the list any more is taken back: a box returns to
  the slot it had (`homes`, with the width it had there in `home_units`), or
  next to that. When a box gets wider and the columns to the right of it move
  over, the homes in them do too. So the list is the truth, and
  every variant of a map can be brought up to date with it at any time.
- **`tidy()`** forgets all but pins, notes, zones and the boxes in them. Undo
  is to store the old `Places` again.

`tests/stay.rs` makes changes one after another and looks at every pixel.

## The site in the center

`Places::center` is the site that the others stand around (`around` in `layout.rs`): as many bands
above it as below, what is linked to it next to it, and the internet right above it.

- **Found by itself** (`Survey::busiest`) in a new layout only: the site with links to the most other
  sites, when there is just one such. Not when the upper rows of one site stand above all others (`hub`).
- **Chosen by a person:** `Network::center`, from a change of the kind `center`. Only the frames are
  dealt out again (`deal`); what is in them stays. A site that was the `hub` gets all of its devices
  into its frame, so there everything is laid out again.
- **Taken back:** `Places::before` holds everything as it was before the choice, and is brought up to
  date with the network. After tidying up there is no such thing, and the layout is a new one.
- A new site takes a free place at the end of a band or below, as always. Tidying up balances it.

`tests/center.rs` has the tests.

## Rules worth knowing

- **Names are not in the input.** A new name can never move anything.
- **The name of a site** has two lines of room, up to the first line that comes into its frame
  (`widen_titles`). So a new line can make a name wrap, but never moves a box.
- **A line that several boxes share goes straight on as long as it can**, and splits right above them: of
  two ways that cost the same, `climb` takes the one that turns nearer to the box.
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
  to access switches. The room is the same whatever the words are. A link with
  a name of its own (`named`) gets room anywhere on its line where nothing else
  is.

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

`stay.rs` makes changes one after another, a tenth of `MAP_RUNS` times. The
smaller number of all of them runs on every pull request.

`web/e2e/map-drawn.spec.ts` measures the page, in Chromium and in Firefox: at
browser zoom from 50 to 200 %, in both themes, all of the map and then closer,
every word is inside its box, and nothing is on top of a box or a word. Some
names in it are long, wide or not Latin (`width` in `map/map.ts` guesses how
wide words are). Its maps are in `e2e/maps.json`, as the server sent them for
made-up networks. When the answers get a new required field, add it there.

Never put the map of a real network into the repo, not even without names.

## In the server

`sentinel_server::maps` decides what is on a map, `sentinel_store::maps`
(table `maps`, migration 0100) keeps the places and the drawing, and
`api/maps.rs` puts names, states and traffic to it.

| Request | What it does |
| --- | --- |
| `GET /api/v2/maps` | The folders with a map: sites, folders with several sites, and the highest one the caller can see |
| `GET /api/v2/maps/places` | For the map of the sites: the cables between each two sites, and where its background comes from |
| `GET /api/v2/maps/{folder}` | The drawing, and the devices, links and sites on it. `access`, `access_points`, `servers` and `fold` say what to show; each combination has places of its own. `watching=true`: somebody looks at it now |
| `GET /api/v2/hosts/{id}/map` | `{"folder": 3}`: the smallest map with this host that the caller can see, or null. One that somebody hid there is looked for on the maps above |
| `POST /api/v2/maps/{folder}/tidy` | A new layout for all but what is pinned. Needs `inventory.edit` everywhere, as a map is the same for all |
| `DELETE /api/v2/maps/{folder}/tidy` | Back to the places from before |
| `POST /api/v2/maps/{folder}/changes` | Saves changes by hand: `add`, `remove` (ids) and the `revision` that they began with. Answers with the map. 409 when someone saved since. Same permission as tidying up |
| `POST /api/v2/maps/{folder}/changes/preview` | The same map with these changes, without saving anything |

- **On the map:** hosts whose Role is core, distribution, access, router or
  firewall, and those added as a network device without a role. Access points
  and servers when asked for; otherwise the switch they are on says how many
  there are. Hypervisors show with the servers, but have a `kind` and a count of
  their own (`World::is_hypervisor`). A host without a role whose neighbors all hear a server
  (`heard_as_servers`) counts as one, also when it was added as a network
  device, unless it leads to a second device or to the internet.
- **Lines:** the links of [`connections`](connections.md), and one to the internet
  for each port with the role `wan`.
- **Standby and pairs** come from the [redundancy groups](redundancy.md) only
  (`World::redundant_links`). A link between two hosts of a group is that of a
  pair. Standby is a link on a backup port or circuit, and one of a backup host
  to a device that a primary one is linked to as well: the only way to a device
  is no standby. `redundancy` of a link says `pair`, `standby`, or `in_use`
  while the group runs on its backup; that changes how it looks, not the drawing.
- **Other ways to look** (`maps/routing.rs`, `World::arrange`, after the world was
  read): `group=role` draws it as a
  `whole`: all on the ground that sites share, so that every row has its name; `group=vlan` gives the VLAN number in
  its place, so the layout knows nothing of VLANs. The VLAN is the one that most
  switches have the MAC address of the host in, and that address comes from an ARP
  table. `routing=true` keeps routers, firewalls and switches with ARP entries on
  two ports or more, and links those that have each other in their ARP tables, by the
  MAC of a port or by the address of the host (`store::routed`). Such a link has an id
  above `ROUTED`, made from its ends, and `arp` as its source. A virtual interface has no speed that means anything
  (`maps::ports` leaves it out), so the use is that of the cable between the two, kept in
  `World::under`. Each way is a variant
  with places of its own; pins, notes and zones only count in the usual one.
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

### Changes by hand

`sentinel_store::map_changes` (tables `map_changes` and `map_revisions`,
migrations 0101 and 0104) keeps one list per folder: `move`, `name`, `center`, `hide`, `note`,
`zone` and `link`, each with who and when. `maps/hand.rs` turns it into what
the layout needs.

- **One list for all variants.** Whether servers or access points show makes no
  difference to what was changed.
- **The latest one counts:** a second `move` of a device replaces the first, and
  so do names. The rest adds up.
- **`revision`** goes up with every save. It is compared inside the
  transaction that saves, so two people can never save on top of each other.
- **A drawn cable** is a row in `links` with the source `person`, and so on every
  map. Links that were only worked out, or that only one end told over CDP, go when they are
  between its two devices or on its ports
  (`Drawn::replaces`, `draw_cable`); a port of any other link is taken. Any other drawn link is only in the list; its id on the map is the
  change's id plus `LINE`. The state of its service gives its color.
- **Hidden** hosts and links are left out before the layout, so nothing hangs in
  the air.
- **Audited** as `map.edit`.

States come from the checks, traffic from the last reading of each port
(`device_values`). Both ends of a link count the same traffic; the newer
reading is shown.

### Fast numbers (C6)

`maps/fast.rs`. A request with `watching=true` names the ports on the map; each host
among them gets a task that reads those ports every 10 seconds, until nobody has
asked for them for a minute. The page and TV mode ask every 10 seconds, but only
while their tab can be seen.

- **At most 64 ports per device**, and only traffic and errors: one question per
  port. A device that does not answer rests for a minute.
- **Polls come first.** Only one reader at a time talks to a device, so a reading takes 5
  seconds at most, and is left out while a poll is at work.
- **A rate covers 30 seconds**, because many devices renew their counters only every
  few seconds. Three `Track`s take turns, so there is a new rate every 10 seconds,
  with the same rules about restarts and counters that go around as in a poll.
- **Nothing is stored.** The numbers replace those of the last poll in the answer when
  they are newer. Graphs, checks and alerts only know the polls.
- With `SENTINEL_CHECKS` off there is no such task.

### Other sites

A link to a device outside the map leads to a box for its site: device `-1000 - site`
(`maps::neighbor`), of the kind internet, so the layout needs no rule of its own. With more than 12
of them (`MOST_NEIGHBORS`), or without a site, it is `ELSEWHERE` as before.

- **VPN tunnels** (`World::tunnels`) get a line to such a box only where no cable leads to the same site.
  They are not drawn between two devices of one map: that would be new lines on every large map.
- **A drawing is the same for everyone**, so it holds the ids of sites that a reader may not see. Their
  names are only in `neighbors`, and only for who sees the site. Nothing tells which device or port is
  at the other end. That it is down is told only to who sees its site.

## The page

`web/src/map/` with `pages/NetworkMap.tsx`. It draws the numbers of the
drawing as SVG and never moves anything.

- `map.ts` says how boxes and lines look, without React, so it has the tests.
  What is down comes first, then the color that was asked for. A reading older
  than 15 minutes counts as none, and links that were only worked out are
  dotted.
- **Not seen, but reached through** (`maps/reached.rs`): a host and a parent (`host_parents`) get a
  line with the basis `reached` when both are on the map and no way over links leads from one to
  the other. A way over another parent of the host does not count, so a second uplink that nobody
  saw still shows; links that somebody hid do count, so none comes back that way. The line is made
  for the drawing only: it is in no table, counts for no site's main switch, is not on the map of
  the sites, and has no state. The layout treats it as a link, so the box stays in its place when
  the real one takes over.
- **Trunks:** the lines of a trunk are drawn together, the worst last, so the
  part they share has its color.
- **Three levels of detail** (`Picture.tsx`): everything from a scale of 0.65,
  names only from 0.5, and below that each site as one box (a map with one
  site keeps its boxes and their names, as long as a box is 40 pixels wide).
  A click on a site goes to at least 0.5, so that its devices show. Words grow in the
  drawing as you zoom out, up to the room they have, so that they stay
  readable. `Drawn` is memoized: moving the map draws nothing anew.
- **Confirmed only:** while a change is being confirmed (`state_type` is `soft`), a device keeps
  the state before (`CONFIRMED` in `store/status.rs`), so the map and the list of problems agree.
- **Fresh:** the query has the `LIVE` meta, so a changed state loads the map
  again, and it loads every 10 seconds for the traffic (once a minute on a site's
  page). When that fails, the map
  turns gray and says since when.
- **Editing** (`use-editing.ts`): every step is sent to `changes/preview`, and what
  comes back is shown. The browser only finds the slot under the pointer, from
  `Drawing.grids` (`edit.ts`). Undo goes back to the list from before the step.
- **Sites first** (`wholeOf`): the map of one site is a step into the smallest map with several sites that
  it is part of. Without `?folder=`, the page opens that one, not the site someone was in last.
- **What the pointer is on** (`litBy`): lines and boxes that it is not linked to get faint. Only for a mouse,
  and never while the map is edited.
- **A jump is a short move** (`glide` in `use-zoom.ts`), not with `prefers-reduced-motion`.
- What someone chose to see is kept in their browser (`use-map-view.ts`).
  `?folder=` and `?host=` in the address open a map and choose a device.
  Access switches then show even when they are turned off, until somebody
  changes a setting.
- **Only to look at** (`Still.tsx`): the same picture, always all of it and `inert`,
  on the page of a site (`SiteMap.tsx`) and at `/tv/map?folder=` (`pages/TvMap.tsx`).
  What it says must therefore also stand beside it in words.
- **Moving traffic** (`Stream.tsx`): one canvas on top of the SVG, as animating the
  dashes of every SVG line would have the browser draw all of the map each time. `flow.ts` splits
  trunks into parts and adds up what they share, and says how many rows, dots and how fast; `traffic.ts`
  gets the numbers from a map of devices or of sites. A row of dots is one dashed stroke whose offset
  moves. It draws 30 times a second at most, and spends at most a fifth of the time on it: a slow
  computer gets fewer pictures. Only what is in view is drawn, a hidden tab draws nothing, and with
  `prefers-reduced-motion` it draws once per change. Labels and notes are left out of it (`holes`).
- **Round corners** (`bend.ts`): the server sends right angles; the web app rounds them, for the lines
  and for the rows of dots beside each other. A line curves out of the one it shares: it starts a bit
  earlier on it, and is drawn under it (`curved` in `flow.ts`, `ownPart` in `traffic.ts`). A trunk with
  more rows than what goes on from it gets narrower at its end (`narrow`).
- **Colors of shared lines**: moving, each link's dots keep their color, in proportion to the traffic
  (`mix`, `dotsOf`). Standing still, a line that sites share has the color most of its links have, so
  that one busy link does not color all of them (`order` in `SitesPicture.tsx`).
- **Show on map** is one of the quick actions of a host (`host/QuickActions.tsx`),
  so problems have it too.

## The map of the sites (D5)

`/maps` (`pages/Maps.tsx`) lists the maps, with how many devices are down on each,
beside a geographic map (`GeoMap.tsx`). `geo.ts` has the arithmetic, without React.

- **Positions** come from the folders, states from the surveillance board, and the lines
  from `GET /maps/places`: every cable between network devices of two sites that the
  caller sees. A line that someone only drew on one map does not count.
- **Nothing covers anything:** sites closer than a spot is wide become one spot, and a label
  that has no room is left out. `geo.test.ts` checks that with random places.
- **No map library.** The background is a few pictures (`<img>`) in the usual grid of
  map servers, under an SVG in pixels. Fit chooses a scale at which they are sharp. In
  the dark theme a filter turns the light map around.
- **Off by default** (`maps.tiles`), as the map server sees who looks at which place. The browser
  loads the pictures itself, only those on screen. OpenStreetMap's
  [rules](https://operations.osmfoundation.org/policies/tiles/) ask for the `Referer`, which the
  rest of the app never sends, so the pictures have a `referrerPolicy` of their own, and for the credit
  on the map.
- **The page's CSP** gets that one server in `img-src` (`web.rs`), and nothing else. It is
  fixed when the page loads, so an open page needs a reload after the setting changed; the
  map says so. `maps/tiles.rs` lets only a plain server name into the header.

## The organization view (C4, D2)

One box per site. `sentinel_map::sites` lays it out, apart from the map of devices, as it is a much
simpler drawing. Up to 16 sites stand **around** the main one with straight lines; more stand in
**rows** and hang from shared trunks. `sites(net, old)` returns the drawing and what to remember.

**Why nothing can overlap**

- Around: the places are cells of a grid of five by five, and only the outer ones are used. No line from
  the middle crosses another cell.
- Rows: a box hangs from the trunk above its row. The trunk down the middle has a column of its own.
- A link between two neighbors in a row crosses only the gap between them. Any other gets a track
  below its row and a lane beside the middle trunk. At most 6 of those per site and 40 in all are drawn;
  `more` counts the rest, and the page says that they are in the list.
- `check()` looks at the result. With a fault, everything is laid out again, and when that has one too, it is
  a grid of boxes (`plain`). `tests/sites.rs` draws random organizations, as many as `MAP_RUNS` says.

**What stays where it is:** the main site stays the main one while it has links, unless a person chose
another (`Sites::center`), and each site keeps its slot. A
new one takes a free slot. It is stored in `maps` like the others, with the variant `sites`.

**In the server** (`api/site_map.rs`, `GET /maps/{folder}/sites`):

- A link is a cable between network devices of two sites, or a circuit with `leads_to`. A circuit on a port
  of such a cable is that cable, with the speed that was ordered.
- `World::heads` picks the device that stands for a site: core, distribution, a switch without a tier, router,
  firewall, then the one with the most cables. Its state is that of the site, and the latency is the `rtt_avg` of its ping.
- **VPN tunnels** (`maps/tunnels.rs`, `tunnels::between`) are links with `vpn` as their source. The two ends are
  one tunnel when their addresses are each other's. One that is down and has no check is `unknown`, as it can be
  meant to be. The line of a site only follows a tunnel when no cable or circuit is known, as a tunnel runs
  through one of those.
- **OSPF and BGP neighbors** (`store::sessions`, `routing::exchanges`) are a link between two sites only where no
  cable, circuit or tunnel is known: they use one of those. A neighbor is found by its address, that of a host
  or of a port of just one host in an ARP table. In the Layer 3 view, they are named on the link that the ARP
  tables show, or are a link where there is none.
- `on_backup` comes from the redundancy groups: the site that a group cuts off, else the one it belongs to.
- Who sees only some sites gets only those, and the links between them.

**In the browser:** `map/sites.ts` turns that into words and colors without React, `SitesPicture.tsx` draws
it, `Organization.tsx` is the page with the list. What to show is kept with the other choices in `use-map-view.ts`.
