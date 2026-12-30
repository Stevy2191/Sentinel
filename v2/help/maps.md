# Maps

**Visualize > Maps** shows where your sites are, and lists every map that
Sentinel draws by itself.

## Where the sites are

Each site is a spot in the color of its worst host, with its state as a sign.
Click one to open its [page](sites.md). Lines are the links between the network
devices of two sites, colored like those on the [network map](network-map.md): point at
one to see how busy it is.

- **Moving around:** drag the map, and use **+**, **−** or Ctrl and the mouse wheel. **Fit**
  shows all sites again.
- **A spot with a number** is several sites close together. Click it to get
  closer; sites at the same place open as a list.

### Give a site its position

1. Choose **without a position** above the map, then the site. Or edit it under
   **Configure > Folders and sites**.
2. Type the **Address**, choose **Search**, and pick the right place.
3. Or fill in **Latitude** and **Longitude** yourself. Many maps on the web copy both at once, such as
   `30.27, -97.74`: paste that into **Latitude**, and both fields are filled in.

### Search for an address

**Search** beside the address of a site asks OpenStreetMap for places that fit. It is sent
only when you choose Search, never while you type.

- **Nothing was found:** add the city and state, and write names in full, such as
  `State Highway 105`.
- **The street was found, but not the number:** OpenStreetMap does not know every
  house. Your address is kept; check the position on the map.

OpenStreetMap then sees that address and the internet address of this Sentinel server. An
administrator can turn the search off, or use your own server that runs
[Nominatim](https://nominatim.org/), under **Admin > Settings > Map of the sites**. The
public server is free and shared, with
[rules for its use](https://operations.osmfoundation.org/policies/nominatim/): Sentinel asks at
most one question a second and keeps the answers for a day. The Sentinel server needs the
internet for it (HTTPS to `nominatim.openstreetmap.org`).

### Streets behind the sites

At first there is no background, because a map server sees who looks at which
place. An administrator turns it on under **Admin > Settings > Map of the sites**:

- **Streets from OpenStreetMap** needs nothing else. Each browser loads the pictures
  itself, so it needs the internet. OpenStreetMap then sees the address of whoever looks,
  the area on screen, and the address of this Sentinel server.
- **Your own map server** keeps all of that inside. Type the address of its pictures with
  `{z}`, `{x}` and `{y}` in it, and the credit that its map asks for.

Pages that are already open need a reload to show it. **The background did not load** means
that, or that your browser cannot reach the map server.

## All maps

There is a map for each site with network devices, and for each folder with
several of those sites. **Down** counts the devices that are down or cut off, not those in a
[downtime](downtime.md). Click a map to open it; see [Network map](network-map.md).
