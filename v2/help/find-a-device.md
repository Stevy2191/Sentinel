# Find a device

**Tools > Find a device** says which switch and port something is plugged into,
which address it has, and where it was in the last 30 days. It finds everything
your switches and routers have seen, not only the hosts in Sentinel.

## Search

Type what you know:

| What | Examples |
| --- | --- |
| Name | `front-desk`, a part is enough |
| Address | `10.20.50.32`, or its start: `10.20.50.` |
| MAC address | `3c:22:fb:9a:10:4e`, `3C22.FB9A.104E`, `3c22fb9a104e` |
| Part of a MAC address | `104e`: at least 4 characters from its start or end |
| Maker | `brother`, at least 3 characters |
| Serial number | Of a host in Sentinel |
| Room or wall jack | `Room 214`, `2B-17`, once your [patch list](wall-jacks.md) is in |

When one device fits you see all about it, or else a list to choose from. The search
at the top of every page (`/`) also has **Find … on the network**.

## Read the answer

| Under **Plugged into** | Means |
| --- | --- |
| Nothing more | It is on this port |
| Through ap-lobby | On Wi-Fi, through the access point on this port |
| Through sw-07, or Behind another switch | This port leads to a switch that Sentinel cannot read, and the device is somewhere behind that |
| Only its address is known | A router has its address, and no switch that Sentinel reads has it |

**The way to it** goes from the farthest device that has it in its tables down to its
port, with the speed of each link and how much of it is used. A link marked
**Worked out** is not reported by the devices themselves: Sentinel concluded it from
MAC tables.

**Hidden by the device** as the maker means that it made its MAC address up, as phones
do on Wi-Fi. Such a device can come back with another address.

## Where it has been

The table has every port it was on in the last 30 days, with its VLAN and address
there. Switches are read every five minutes, so a stop of a few minutes may not show.

A host that runs at another site than its own is marked on its page and in the
Hosts list: see [When a server runs at another site](running-at-another-site.md).

## Look up a list

Press **Paste a list** and put a MAC address, address, name or serial number on each
line, up to 500. In a line copied from a spreadsheet only the first column counts.
Names have to be whole here, with or without the domain. **Export CSV** saves the
answer.

## Nothing found?

- The switch it is on has to be [a host in Sentinel](add-a-device.md) with SNMP.
- Something that sends nothing for five minutes drops out of a switch's table. You
  still find it, with the time it was last seen.
- You see what the hosts in your folders have seen. When a device is on a switch
  elsewhere, the answer says **A device you cannot see**.
