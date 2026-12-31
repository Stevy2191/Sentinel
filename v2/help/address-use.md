# Address use

**Tools > Address use** shows your subnets, which of their addresses are in use, and what
needs a look: an address that two devices use, a DHCP range that runs full, or a name in
DNS that leads to the wrong address.

## Where the subnets come from

Your routers and firewalls tell which subnets they have, when Sentinel reads them over
SNMP. They show up by themselves, with the name and the VLAN of the router's port. Point
at a VLAN to see who says so. On a UniFi gateway the VLAN is the number in the name of the
interface: `br50` is VLAN 50. `br0` is its default network and has no number.

**+ Subnet** adds one that no router tells of. To give a subnet another name, VLAN or
site, open it and choose **Edit**. What you leave empty stays as it was found.

Only IPv4 is counted. Networks of the internet, such as the one between you and your
provider, are left out unless you add them. So are the networks that a server makes for its
own containers.

## Read the list

| Column | Means |
| --- | --- |
| **Used** | Share of the addresses that somebody had in the last 30 days |
| **Addresses**, **Free** | The same as numbers |
| **DHCP range** | How many addresses of the range were in use in the last 24 hours |
| **Needs a look** | See below |

An address counts as used when a router saw a device with it, when it belongs to a router
or to a host in Sentinel, or when a scan found something there.

The search takes a name, a site, a router, a VLAN or an address: `10.20.53.9` finds
the subnet it is in. **Export** saves the list for a spreadsheet.

## Look at one subnet

Click a subnet to see every address as a square.

| Square | Means |
| --- | --- |
| Blue | In use in the last 24 hours |
| Dark blue | Not seen today, but in the last 30 days, or it belongs to a host that does not answer |
| Empty | Free |
| ✕ red | Two devices use it |

Click a square to see only that address in the table below, with its device and where it is
plugged in. A subnet larger than 256 addresses is shown in parts; choose one at the top.

Before you give a free address to something, ping it with the
[network tools](network-tools.md). A device that is turned off for months looks free here.

## What needs a look

**✕ Used twice**: a router keeps switching between two devices for one address, so both
have it. Both are in the list with the port they are on. Usually someone typed an address
into a device that DHCP gives to others as well. Change it on one of the two.

An address that one device gave up and another one got later is not in this list.

**▲ DHCP nearly full**: 90 % or more of the range was in use in the last 24 hours. New devices
may get no address soon. Make the range larger, or the lease time shorter.

Sentinel cannot read the range from most devices. Open the subnet, choose **Edit** and enter
the first and the last address that your DHCP server hands out.

**▲ DNS says …**: DNS has a name for this address, and that name leads to another address.
Mostly it is an old entry that nobody deleted. Sentinel asks DNS once a day. A device with
several addresses, such as a router, may have one name for all of them; when Sentinel knows
that both addresses are on the same device, it does not warn.

Sentinel also leaves out what nobody can clean up: names that three or more addresses share,
such as "iphone"; phones that make up a new hardware address for each network; and computers
that are connected twice, by cable and by Wi-Fi.

## A FortiGate that hands out addresses

A FortiGate tells for each of its DHCP servers how many percent of the addresses are in use.
Sentinel offers these as checks under **All data** on its [page](host-page.md), such as
**DHCP server 3, addresses in use**. The FortiGate does not tell which network that is. The
number is the one in its configuration: `show system dhcp server` lists them as `edit 3`, each
with its interface. It warns at 85 % and is critical at 95 %.
