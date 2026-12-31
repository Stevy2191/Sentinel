# Network map

**Visualize > Network map** shows your routers, firewalls and switches and the
cables between them. Sentinel draws it by itself and keeps it up to date.

## What is on it

- Hosts with the role **core**, **distribution**, **access**, **router** or
  **firewall**, and hosts added as a network device. Set the role on the host's
  page, under **Tags**.
- Servers, NAS devices, cameras, printers and phones are not on it. You can add
  servers and hypervisors under **View**. A box with a double border is a
  hypervisor: a host with that role. A NAS or server that tells the switch what it
  is counts as a server even if it was added as a network device. If one still
  shows, set its role to **server** or **storage**.
- Links come from LLDP and CDP, which devices use to say what they are connected
  to, and from the MAC tables of switches. Turn LLDP on where you can: without
  it, some links are missing or not certain.
- A port with the role **internet** is a link to the internet.
- Devices without any known link stand under **Not linked**.

## Start with the sites

With five sites or more, the map opens with one box per site. **Click a site** to
see its devices, as large as the page allows. At the top stand the sites that it is
linked to, by a cable or a VPN tunnel: click one to go there. **All sites**, at the
top left, leads out again.

The switch at the top says what a map of several sites shows:

| Choose | It shows |
| --- | --- |
| **Sites** | One box per site, and how it is linked to the main one |
| **All devices** | Every device of every site on one large map |
| **Links** | A list of all links between the sites, those that need a look first |

Sentinel remembers what you chose.

A site with links to more than 12 others shows them as one box, **Other sites**.
**Another site** is one that you have no access to. A VPN tunnel only shows where
no cable leads to the same site. A red line there means that the link, or the device at its
other end, is down.

A site's box names its main switch, how many network devices it has, and its
link: speed, how much of it is used, and how long a ping takes. `200M · 43% · 6 ms`
is a line of 200 Mb/s that is 43% used.

- **✕, red:** the main switch of the site is down, or cannot be reached.
- **▲, amber:** something else needs a look: a device there is down, its link is
  busy or down, or the site runs on its [backup](redundancy.md).
- Sites in a row share a line. It has the color that most of their links have.

Click a site for its devices, or its line for the links in the list. Sites
without a known link to the main one stand below, under **No link known**.

**Where the links come from:** cables between devices of two sites show by
themselves. A line that Sentinel cannot see, such as one through a provider, is a
[circuit](sites.md#internet-and-circuits): add it on the page of the site and choose
where it **Leads to**. Fill in the speed you pay for too, as the map compares with that.
A [VPN tunnel](vpn-tunnels.md) shows when Sentinel monitors the firewalls at both ends. It has
no speed of its own. One that is down shows as **Not known** until you turn its alerts on,
as some tunnels are meant to be down. Where none of these is known, two routers that exchange
routes over OSPF or BGP show as a link, which says that there is a line to write down.

**The main site** is the one that most others hang from, or the one that somebody
[put in the center](#which-site-is-in-the-center). The **main switch** of a
site is the one with the role **core**, else **distribution**, else the one with
cables to the most other switches, routers and firewalls. Access points do not count.

## Read it

| You see | It means |
| --- | --- |
| Green, amber or red line | Under 70%, 70 to 90%, or over 90% of its speed is used, in the busier direction |
| Red, dashed line | Down, or a device on it is down |
| Gray line | Nothing was read in the last 15 minutes, or its speed is not known |
| Dotted line with **?** | Not certain: worked out from MAC tables only |
| Thin, dashed line | Standby: a backup that waits. When it is in use, it looks like any other line |
| Thin, dashed line with **HA** | Between the two devices of a pair |
| Gray dashes and dots | [Reached through](one-outage-one-alert.md), but Sentinel has not seen a link |
| Blue, long dashes | Drawn by hand |
| **2×10G** | Two cables of 10 Gb/s |
| **+ 6 more** | Devices in the same place, folded into one box. It turns red when one of them is down |

Sentinel does not guess what is a backup. Add a [redundancy group](redundancy.md)
on the page of the site: the links of its backups are standby, and a link between
two devices of the same group is that of a pair.

**A gray line of dashes and dots** joins a host to what its page names under **Reached
through**, as long as Sentinel has seen no link that leads there. It says how you set it
up, not what is plugged in, so it has no traffic and never turns red. It goes by itself
once Sentinel sees the real link. If it stays, one of the two does not tell Sentinel who
its neighbors are: check that both answer over SNMP, or draw the cable yourself. There is
no such line for something reached through a device that is not on this map, and none
under **Layer 3 only**.

**Legend**, above the map, says the same in short. Under **View**, **Color of links**
colors the lines by errors per second instead.

While the map is open, also in TV mode, its links are read every ten seconds,
at most 64 ports per device. Each number is the average of the last 30 seconds.
Otherwise they are read once a minute.

## See the traffic move

**Show traffic**, above the map, lets dots run along the links, in both directions
at once. More traffic means more dots that move faster, and a wider line. The words on
a line then say how much goes each way: `↓361M ↑4M` is 361 Mb/s to the lower box and
4 Mb/s back. The choice is for you alone, and counts in TV mode and for the map of the
sites too.

- Dots have the color of their link and keep it where links share a line, so you can
  follow a busy one all the way.
- Ten times the traffic is always the same step, from 1 kb/s to 10 Gb/s, so that small
  networks show a difference too. Where links share a line, their traffic adds up.
- A link stays still when it has no traffic or nothing was read lately, and when it is
  down, standby, not certain, not seen or drawn as a line that is no cable.
- If your computer is set to show less motion, the dots do not move.

## Look at it another way

Two choices under **View**, for you alone:

- **Group by** says what stands together in a frame. **Site** is the usual one.
  **Role** has no frames, only the rows: edge, core, distribution, access.
  **VLAN** puts devices together that have their address in the same VLAN.
  Sentinel learns that from the ARP table of a router and the MAC tables of
  switches; without them, a device stands under **VLAN not known**.
- **Layer 3 only** leaves the routers, firewalls and switches that route. A line
  means that one has the other in its ARP table, so it can go through switches
  that are not shown. Two that share two networks have two links. Click a line
  to see the VLAN on both ends. The line shows how much of the cable between the
  two is used, as a VLAN has no speed of its own. Without a direct cable, it is
  gray and shows only the traffic.

A switch counts as one that routes when it has devices on more than one of its
own networks in its ARP table, or exchanges routes over OSPF or BGP. To change
the map by hand, go back to **Layer 2 + 3** and **Group by site**.

## Get around

- Zoom with the mouse wheel, or with two fingers on a trackpad. A double click, **+**
  and **−** do the same. Drag to move. **Fit** shows everything again.
- Point at a device or a site: only what it is linked to keeps its colors, so you can
  follow its lines.
- **Go to a site or device** lists the sites. Type a name or the start of an address and
  press Enter to go there, also when the device is at another site.
- On a phone, drag with one finger and zoom with two. **View**, **Show traffic** and
  **Edit layout** are under **Options**.
- Under **All devices**, a site is one box from far away. Click it to go closer.
- Click a device to see its uplinks, what is behind it and its problems, and to
  ping it. Click a line to see its ports, traffic and errors. A line can stand
  for several cables.

## From other pages

- **Show on map**, on the page of a device and of its problems, opens the map
  with that device in the middle.
- The page of a [site](sites.md) shows the map of that site. Click it for the
  full map.

## On a TV

Choose **TV mode**. The map fills the screen, and the names of what is down
stand below it. **Esc** leaves it. To start a TV there directly, open the map,
choose **TV mode** and keep that address. It needs an account of its own; see
[Surveillance and TV mode](surveillance.md).

## Which site is in the center

On a map with several sites, the one with links to the most other sites stands in
the middle, and the others stand around it. Sentinel finds it by itself when it first
draws the map, and again when somebody presses **Tidy up**. It does not change in
between, so the map does not jump. When two sites have equally many, none is put in
the middle. When only one site has a firewall, router or core, those devices stand
above all sites instead.

To choose another one, for everyone: press **Edit layout**, click the name of the
site, then **Put in the center** and **Save layout**. It needs a map with three
sites or more. The site also becomes the main one under **Sites**, once it has a link
to another site. **Undo center** puts the sites back where they were.

After you add many sites, press **Tidy up** to spread them evenly around the center.

## Choose what shows

Under **View**, for you alone:

- **Show** adds access points, servers and hypervisors, or leaves out access switches. What
  is left out is counted on the switch it is connected to.
- **Collapse a group** says how many devices stand side by side before the rest
  is folded.
- **Device labels** shows addresses instead of what is on each device.

## Things stay where they are

A new device takes a free place, and nothing else moves. The place of one that
is gone stays free for a week. The map is the same for everyone.

**Tidy up** lays everything out again, for everyone. **Undo** brings the places
from before back. Both need permission to edit hosts, in every folder.

## Change it by hand

**Edit layout** needs permission to edit hosts, in every folder. What you change
shows at once, but only to you, until you press **Save layout**.

| To | Do this |
| --- | --- |
| Move a device | Drag it, or click it and use the arrow keys. It stays where you put it, also after **Tidy up**. Drop it on another device and the two change places. It cannot leave the frame of its site |
| Let it go back | Click it, then **Unpin** |
| Draw a link | **Draw link**, then click the two devices |
| Confirm a dotted link | Click it, then **Confirm link**. It counts as a cable that you drew. To choose other ports, draw the link instead: it takes the place of the dotted one |
| Draw a link that was not seen | Click its gray dashes and dots, then **Draw as a cable** |
| Write a note | **Add note**, then click where it goes. Drag it to move it |
| Name a part of a site | **Add zone**, then drag over the devices |
| Rename a device or a site | Click it. The name is for this map only |
| Put a site in the middle | Click its name, then **Put in the center** |
| Hide a device or a link | Click it, then **Hide on this map**. It is still monitored |

A drawn link is one of two things:

- **A cable** that Sentinel did not find. Check **This is a cable** and choose the
  ports: those that are up come first. It then counts as a real link, on every map
  with both devices. When only one of the two ports is up, the link shows as down:
  the cable is probably in another port.
- **Anything else**, such as replication between two servers. It is on this map
  only. Under **Color it by**, choose a check: the line turns red when that check
  is critical.

**Undo** at the top takes back your last step. **Changed by hand**, at the right,
lists everything that was ever changed on this map, by whom and when, each with
its own **Undo**.

When someone else saves the same map while you edit it, Sentinel says so. You
can add your changes to theirs, or discard yours.

## Something is missing

- **A device:** check its role, and that its folder is part of the map.
- **It was hidden:** press **Edit layout** and look under **Changed by hand**.
- **A link between sites:** see [Start with the sites](#start-with-the-sites).
- **A link:** open the device and look at **Neighbors**. If nothing is there,
  turn on LLDP on both devices, and check that Sentinel can read them over SNMP.
  Or draw the cable by hand.

## A cable is wrong

Some switches pass on what their neighbors say over CDP (a Cisco protocol) without speaking it
themselves. Two switches behind such a one then seem to share a cable. Sentinel sees through this
when three or more devices are heard on one port. With fewer, draw the right cable: it takes the
place of one that a single device told over CDP. Turning on LLDP on the switch in between
helps as well.

## Related

- [Ports](ports.md)
- [Tags and labels](tags-and-labels.md)
- [Folders and sites](folders-and-sites.md)
- [Sites](sites.md)
