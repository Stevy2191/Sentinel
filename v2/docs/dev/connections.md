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
  (`devices::neighbors`), with the rules from Sentinel 1.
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

### Not seen any more

After 24 hours it is `faded`, after 7 days gone, counted from when nobody spoke of
it though both could be asked. When one of the two is down, cut off, paused or
silent over SNMP, the link stays as it was, however long that takes, and has its
whole week afterwards. A port that turns up in another link ends the old one at
once: that cable was moved.

### Worked out from MAC tables

Only for hosts that nothing better connects. A host's MAC addresses are those of its
ports, or the one that a router has for its address; one that two hosts have says
nothing. It is linked to the port with the fewest stations of the last day, and to
none at all when:

- two ports have as few,
- that port already leads to something: another link, or a switch, access point,
  router or server that is not one of our hosts,
- there are more than 8 stations on it and the host does not have the other switch
  in its own MAC table. A switch that nobody told us of is in between.
