# What is connected to what (developer notes, P4-B)

Which station is on which port, and which devices are linked. Two rules come
from the owner and hold for everything here:

- **What a device reports is a fact and shown as one.** What Sentinel works out
  from it is marked as worked out.
- **Port roles are not used.** They are partly guesses.

## MAC and ARP tables (B1)

`devices::tables` reads them after each full read of the ports (every five
minutes), `store::stations` keeps them. Tests: `tests/connections.rs`.

| Table | Where | When |
| --- | --- | --- |
| MAC table by VLAN | `dot1qTpFdbPort`, with `dot1qVlanFdbId` for which table is which VLAN | First choice |
| MAC table of each VLAN | `dot1dTpFdbPort` in the VLAN's own context (`Device::in_vlan`), for the VLANs in `vtpVlanState` | Cisco, when the first is empty |
| MAC table without VLANs | `dot1dTpFdbPort` | When there is nothing else; VLAN 0 |
| ARP and IPv6 neighbors | `ipNetToPhysicalPhysAddress`, or else `ipNetToMediaPhysAddress` | Every device |

A UniFi switch and gateway were compared with this: the switch has the first
table and the old ARP table, the gateway only ARP tables. All others are from
their makers' documents.

- **Next to the polls, not in them.** A core switch can have 20,000 rows. The
  tables are read by a task of their own, three seconds at a time
  (`Device::walk_on`), and polls of the same device go in between. Eight devices
  at once, at most 150 seconds each.
- **What was not read is not gone.** A table that does not end, a VLAN that does
  not answer or silence never takes anything away. An empty VLAN counts as empty
  only when another one of the switch answered: without the right to read VLANs,
  every one looks empty.
- A device without either table is asked again after an hour.
- Left out: the device's own MAC addresses, those for many stations (multicast),
  ports we do not know, and IPv6 addresses that are only good on their own cable
  (`fe80::`).
- Not read: the ARP tables of single VRFs on a Cisco router.

### How it is kept

`mac_stays` and `arp_stays` have one row for each stay. `until` is empty while the
station is there, as of the last time that VLAN was read (`table_reads`). So a
network at rest writes one row per VLAN and read, whatever its size.

A switch forgets a station that is quiet for five minutes. One that is back on
the same port within a day never left; its row goes on. What nobody has seen for
30 days is deleted (`stations::purge`).

## Links between devices (B2)

`connections::spawn` works them out every minute from what is in the database,
`connections::links` holds the rules (no database there, so read its tests
first), `store::links_between` keeps them. The map and the parents both read
`links_between::list`.

A link is one cable between two of our hosts. A neighbor that is no host is not
in the list; it is on the Neighbors tab.

| Basis | Means | Shown as |
| --- | --- | --- |
| `both_ends` | Both devices say so | Fact |
| `one_end` | One of them does | Fact, told by one |
| `person` | A person drew it, and not both devices confirm it | Fact |
| `worked_out` | From MAC tables only. It can be wrong | Marked as worked out |

- **Which host a neighbor is, and which port of it,** is decided when it is read
  (`devices::neighbors`), with the rules from Sentinel 1. Last of all, a neighbor that says no more
  than its MAC address is the host whose address a router has for it (`store::connected::owners`,
  as in **Find a device**): a switch that does not answer over SNMP is known only that way.
- **A device knows its own port best.** When the two do not agree, each is believed
  for its own end.
- **A bundle is its ports.** One that names the bundle and one that names a port in
  it speak of the same cable. The link has the port, and its bundle next to it.
- **Two cables that nobody can tell apart** are two links with the far ports
  unknown, not a guess at which is which.
- **An id stays.** A link found with one port gets its other port later and is still
  the same row. A hidden one therefore stays hidden.
- **`links_between::changed`** goes up when a link comes, goes or is another one,
  not when it was only seen again.

- **CDP can come from further away.** A switch that does not speak CDP floods it like any
  other frame, so two switches behind it hear each other as if they shared a cable. A port on
  which three or more devices are heard over CDP (`CROWD`) leads to such a switch
  (`Known::crowded`): what it hears over CDP makes no link. LLDP is never passed on like that.
  When nothing else connects the two, the reports are used after all, as better than nothing.
- **What only one end says over CDP gives way** (`Link::gives_way`) to a cable that a person
  draws, as a link that was worked out does.

### Not seen any more

After 24 hours it is `faded`, after 7 days gone, counted from when nobody spoke of
it though both could be asked. When one of the two is down, cut off, paused or
silent over SNMP, the link stays as it was, however long that takes, and has its
whole week afterwards. A port that turns up in another link ends the old one at
once: that cable was moved. One that a single device told of fades at once when that
device says now that the neighbor on the port is none of our hosts (`mistaken`): it was
taken for the wrong one. Nothing goes by a faded link, so parents that waited because of
it go too; one that a person accepted stays until the link is gone.

### Worked out from MAC tables

Only for hosts that nothing better connects. A host's MAC addresses are those of its
ports, or the one that a router has for its address. Two hosts with one address, such
as a server and its website, are both there; a MAC address that two hosts have on their
ports, or for two addresses, says nothing. It is linked to the port with the fewest stations of the last day, and to
none at all when:

- two ports have as few,
- the best port is one of an access point (by the Role tag `wireless_ap`): stations of its
  Wi-Fi are there, and nothing hangs on its cable. The next best switch is taken,
- that port already leads to something: another link, or a switch, access point or
  router that is not one of our hosts. A server or a phone that speaks does not count:
  virtual servers are on the port of theirs,
- there are more than 8 stations on it and the host does not have the other switch
  in its own MAC table. A switch that nobody told us of is in between.

## Parents from links (B5)

`connections::parents` fills in `host_parents` right after the links, so that one
outage is one alert without anybody typing in what is behind what.
`store::found_parents` keeps the rest (migration 0092). Rules and tests without a
database are in the module; `tests/telling.rs` repeats the exit test of phase 2 with
parents nobody typed in.

- **`sentinel_place`** is what Sentinel's server is plugged into. Until it is known
  nothing is filled in. It is found by the address Sentinel uses to reach a device:
  the host with that address, if it has links, or the switch that has its MAC address
  on the port with the fewest others. In a container that address means nothing to
  anyone, so there it has to be set by hand (`PUT /system/place`).
- **`first_at_site`** (migration 0181) holds the devices a person named as the first at
  their site. No link leads from Sentinel to most remote sites, so each needs a start of
  its own. Counting begins at the place, then at those of them that it does not reach
  (`parents::From`, `parents::far`). It also goes on over parents that a person set or
  traceroute found, where no link leads on.
- **A parent is one step closer** to where that began, counted over links that are neither
  hidden nor faded. A host with two uplinks gets two. Only network devices and hosts
  with a MAC table are passed through: a server with two cables leads nowhere.
- **Filled in at once** only when every parent the links could mean is certain (both
  ends say so, or a person drew the link). If one of two uplinks is not certain, all of
  that host's parents wait: with only half of them, an outage of that half would keep
  the host quiet.
- **Everything else waits** in `parent_proposals` for a person. A yes adds the parent
  with its source, so Sentinel still moves it when the host moves. A no goes into
  `parents_declined`, as does a found parent that a person takes away.
- **`host_parents.source`** is `person`, `links` or `traceroute`. When a person changes
  the parents of a host, all of them become `person`, and Sentinel leaves that host
  alone.
- **A found parent goes** when certain links say something else, when a person hides its
  link, when the links now say that it is behind the host, or, for a host that no link
  leads to, when its link is gone. A guess that points elsewhere takes nothing away: MAC
  tables do that for a minute, and a parent that a person accepted would have to be
  accepted again. The other one is proposed, and a yes to it takes the old one away
  (`parents::outdated`). Links of a device that is down stay (B2), so parents do too:
  during an outage nothing moves.
- **Traceroute** only for hosts that are up and have neither link nor parent, once a
  day, eight at a time. The last router on the way that is one of our hosts is
  proposed, never filled in.

| Request | What |
| --- | --- |
| `GET /parents/found` | `{place_known, items}`: what waits, by parent |
| `POST /parents/found/accept`, `/decline` | `{"items": [{"host_id": 7, "parent_id": 3}]}`; what no longer waits is left out |
| `GET /hosts/{id}/around` | `{first, near}`: the neighbors of a host, and on which side each is |
| `PUT /hosts/{id}/around` | `{"first": false, "near": [{"host_id": 3, "side": "through"}]}` |
| `POST /devices/around` | The same as the first, read from a device that is no host yet |
| `GET`, `PUT /system/place` | `{"host_id": 3}`, or `null` to let Sentinel look |

### Asked when a device is added

`connections::around` serves the table **How it is connected** on the Add host form and
in the window on a host's page (`web/src/host/AroundTable.tsx`). A `side` is `through`,
`behind` or `neither`; it is null where nobody can tell, and `set` says that it is more
than a proposal.

- For a proposal, hosts that others are behind while nothing is said of their own
  parents count as a start too. That is good enough to ask, not to fill in.
- `PUT` keeps the answer as pairs with the source `links`, so they move along with the
  cable. Where the links say something else they become `person`, or the next round
  would undo them. A host whose parents are `person` stays that way.
- A device that was only just added has no links yet, so `PUT` makes one, heard from one
  end. The next reading finds it again with its ports, or it fades.
- Neighbors without a host are only shown. The Add host form sends them on to **Add
  hosts** and then puts them in the same answer.
- `POST /devices/around` asks the device itself, so it has the limits and the credential
  rules of `POST /devices/detect`.

## What is connected to a device (B3)

`GET /hosts/{id}/connected` (`api::connected`) works it out when asked; nothing is
stored but names. `connections::place` holds the rules, without a database.

A station is in the MAC tables of all switches on its way. It is shown on the one it
is closest to:

| `how` | Means |
| --- | --- |
| `port` | On this port |
| `access_point` | Through the access point on this port |
| `switch` | Somewhere behind the switch on this port, which Sentinel cannot read. `via` says which one, if it is known; with more than 8 stations and nobody who says what it is, there must be one |
| `arp` | Only the ARP table of this device has it, and no switch |

Of several ports of the same kind it is the one with the fewest stations of the last
day. Where it was more than 15 minutes before it was seen last does not count.

- **Makers** come from the IEEE's list (`assets/oui.tsv.gz`, the same as in
  Sentinel 1). An address the device made up itself has none (`made_up`), as phones do.
- **`host`, `also`**: the hosts that it is, found the same way (`store::connected::owners`).
  An address that the router forgot counts for a day, until something else has it.
- **`says`** is what a station calls itself over LLDP or CDP, matched by its address. The
  access point or switch on a port is so on the port, not behind itself.
- **Names** (`connections::station_names`, table `station_names`): the name in DNS, or
  else what the device calls itself over NetBIOS. Only private addresses are asked for,
  once a day each, eight at a time and at most 100 a minute. NetBIOS is one packet to
  UDP 137; a firewall between Sentinel and a network may note it.
