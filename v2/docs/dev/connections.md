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
