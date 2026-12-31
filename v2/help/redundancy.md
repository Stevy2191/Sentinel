# Links that back each other up

A site with two internet lines keeps working when one breaks, so nobody
notices. Sentinel does: put both in a **redundancy group** and it tells you
that there is nothing left to fall back on.

## What can be in a group

2 to 20 of these, in any mix:

- **Circuits**: the internet lines and other links of a site. A circuit needs
  the port it is plugged in, as that is how Sentinel knows whether it is up.
- **Ports**, such as the two uplinks of a switch.
- **Hosts**, such as two firewalls or two core switches.

Each is a **primary** or a **backup**. Two lines that are used at the same time
are both primary.

## Make a group

1. Open **Visualize > Sites** and click the site.
2. On the **Redundancy** card, choose **+ Group** and give it a name.
3. Under **Add**, pick a circuit, and it is in the group. If you pick a device, also choose
   a port or leave **The whole device**, then choose **Add**.
4. Set each to **Primary** or **Backup**.
5. Choose how bad each state is, and the site that is cut off when all are down.

## How a group can be

| State | What it means | Usual severity |
|---|---|---|
| All up | Everything is up | |
| One is down | One is lost, but a primary still works | Warning |
| On backup | No primary works, a backup does | Warning |
| All down | Nothing works | High or Disaster |
| Unknown | The devices do not answer, so Sentinel cannot tell | |

You choose the severity of each. For the first two you can also choose that
nobody is told. A port that was turned off on its device does not count as
up, and it does not open a problem while a primary works.

A state has to last for about 30 seconds before it becomes a problem.

## When a whole site is cut off

Choose **the site that cannot be reached when all are down**. Then, when every
link is down, you get **one** problem, "Annex is unreachable", instead of one
for each host there:

- The hosts of that site become **Unreachable** and open no problems of their
  own.
- The problems of the links themselves are listed below the one problem.
- When the links are back, Sentinel checks the hosts again. What is still
  broken then is told.

If the device that has the links is down itself, that device is the problem,
and the group is listed below it.

## Running on a backup when nothing is down

Traffic can move to the backup while every link is up. Sentinel notices this
without a group:

- **Default route**: goes out of another port, or to another router, than usual.
- **HSRP and VRRP**: the standby router took over.
- **Firewall pair** (FortiGate): the other unit is in charge.
- **BGP and OSPF neighbors**: a neighbor is lost.
- **Two Catalyst switches that act as one** (VSS): one of the two is gone, the link between
  them is down, or a cable of that link is.
- **SD-WAN lines** (FortiGate): a line is dead by one of the firewall's own health checks,
  even if its port is still up. A line without a health check is not seen.

These checks are offered when a device has them; you find them under **Watch more**
on the page of the host. What a check sees first is how it should be. Anything else
is a **Warning**, "Traffic is on a backup path", and ends when it is back.

Did you change it on purpose, such as a new provider? Open the check or its problem and
choose **This is how it should be**. The next check writes down what it sees then.

If a group has the port with the default route, the group says it too: "Running on the
backup, Radio, though Fiber is up."

## Watch the route to an address

Two links between your own sites have no default route that tells which one is used.
Let Sentinel follow the traffic instead: edit the group, and in **Watch the route to**
enter an address on the other side, such as a server at Annex.

- Sentinel runs a traceroute to it every minute, and the **Redundancy** card says which
  part of the group it goes over.
- When it goes over a backup though a primary is up, the group is **On backup** and you
  get a problem, with the severity you chose for **When it runs on a backup**.
- Choose an address behind the router of the other side, not that router itself.

**"Passes none of these"** means that Sentinel did not recognize any part of the group on
the way. Sentinel knows a port by its own address and by the router at its other end, from
the ARP table of the device. So put the ports in the group that have the addresses, such as
the WAN port of a firewall or the VLAN of a switch. Routers that do not answer a traceroute
are not seen either. The group then works as it does without an address.

## Where you find it

The page of a site shows how each group is and what is in use. The page of a problem
also shows how each part is.

Each group has its own check, on the device of its first primary. It has the
history, the problems and the alerts, and you can use it in rules and downtimes as
any other. You change or delete it only through its group.

You need the **Edit inventory** permission to change groups.

See also [Sites](sites.md), [One outage, one alert](one-outage-one-alert.md) and
[Folders and sites](folders-and-sites.md).
