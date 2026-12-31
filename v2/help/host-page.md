# A host's page

Click a host's name in any list to open its page. The top line shows its
state, address and folder. If the device has a web page of its own, the
address links to it. Beside it are **Check now**, **Tools** and **More**; see
[below](#check-now-and-tools).

Problems that are open right now are listed above the tabs.

## Overview

- **Last 24 hours**: what says most about this kind of host. A UPS shows its
  battery and load, a switch its CPU and memory, a website how fast it answers.
  **All graphs** has the rest.
- **What's monitored**: its services, the worst first, with what the last
  check said. Rest the pointer on a name to see its last 24 hours. **Edit**
  and **Delete** beside a service change or remove that check; **Add
  service** adds one.
- **Read over SNMP** (devices only): asks the device what it is and offers its
  health to watch. The host keeps its checks and history. Once it is read this
  way, **Watch more** offers what is not watched yet.
- **Recent events**: when something changed state.
- **Place in the network**: what the host is reached through and what is
  behind it, so that [one outage gives one alert](one-outage-one-alert.md).
- **About**, **Tags and labels**, **Custom fields**: what you know about it.

The page updates by itself; there is no need to reload it.

A device that is read over SNMP also shows, as far as it tells:

- Its maker, model and version, beside its address.
- Its [front panel](front-panels.md), if it is a switch or a router.
- **CPU**, **Memory**, **Temperature** (the hottest sensor), **Ports up** and
  **Uptime**. A [UPS](ups.md) shows **Power**, **Battery**, **Battery time left** and
  **Load** instead of its ports.
- **Busiest ports**: those with the most traffic right now.

## A server with the agent

A server with the [agent](install-the-agent.md) has its own first page and tabs.
A tab carries **▲** or **✕** and a number when checks of what is in it are in trouble.

- **Overview**: CPU, memory, the fullest disk and the network right now, a day of
  CPU and memory, and the **Latest events**: what went wrong, and what came right
  again. Click a number for the rest.
- **Disks**: how full each one is, and when it is **Full in** at the pace of the
  last week. That takes two days to know. The color is that of the disk's check;
  click the name to open it. Below it, how busy each disk is with reading and
  writing. **RAID and ZFS pools** is there on a Linux server that has them.
- **Network**: what goes in and out through each network card.
- **System services**: what runs on the server. **Docker containers** are there when
  [that is turned on](docker.md); **Linux services** or **Windows services** are
  the programs that the server starts by itself, and whatever failed. Those in
  trouble come first. **Monitor** turns one off that
  [you do not care about](server-checks.md#turn-off-one-you-do-not-care-about). **Open ports** are those on which a program waits; see
  [open ports](server-checks.md#open-ports). This is not the list of checks; that is **Services**. See
  [what is checked](server-checks.md).
- **Services**: what Sentinel checks, the worst first. **Triggers** and
  **Everything it reports** (called All data on other hosts) open from here.
- **Settings**: also About, tags and labels, its place in the network, and the
  **Agent**: its last report, its version, what it uses itself, whether the
  server's clock is right and how many people are signed in. **Reports waiting**
  shows only while it catches up.

While the agent is silent, the page says how old its values are.

## Interfaces

Every port of the device, with its state, speed, traffic, load (the busier
direction, in percent of its speed) and errors. VLANs and tunnels are left out
until you choose them under **Show**. They are listed in the
order of the device. Click a port for [its own page](ports.md) with its graphs.

| State | Means |
| --- | --- |
| Up | Something is connected and works |
| Down | Nothing answers at the other end; most often there is no cable |
| Off | Someone turned the port off on the device |
| Gone | The device does not have it any more, such as a removed module |

**Connected to** is what the device hears on the port; see Neighbors below.
**Alerts** says whether you are told when the port is in trouble. Uplinks,
links to other switches and internet ports are on by themselves; for any other
port, click it and choose **Turn on**.

To change several ports, tick them and choose **Change role or alerts**.
**Traffic by month** adds up the ports you ticked.

**Role** is what a port is for, such as an uplink or a server. It is empty until
you choose one.

Traffic is read every 5 minutes, so a new device shows it after about ten.
A port keeps its history when a restart gives it another number.

## Neighbors

What the device hears on its ports from switches, access points, phones and
others that speak LLDP or CDP. If nothing shows, both may be turned off on the
device.

- **Not in Sentinel**: nobody watches it yet. **Add host** opens the form with
  its name and address filled in, and brings you back here once it is added.
- To add several, tick them and choose **Add hosts** below the list. Sentinel asks
  each one over SNMP what it is and fills in the type. Correct what is wrong,
  choose one folder for all of them, and add them together. Any that cannot be
  added stay in the window and say why.
- A yellow **Last seen**: the port is down, so nobody can tell whether it is
  still there.
- **Gone**: the port is up and it is not there any more. It is taken off the
  list after 90 days.
- **Link bundles**: ports that work as one, how many of them are up, and what
  they can carry together.

**All devices** lists everything on the ports of a switch, also what does not
say who it is, such as cameras, printers and computers. It comes from the
switch's own table of MAC addresses, read every five minutes, and stays on the
list for a day.

- A device is listed on the switch it is closest to. **Through** says which
  access point or switch is in between; **1 of 11 on this port** means that
  many share the port and nothing says what is in between.
- **Not seen by a switch**: only this device's list of addresses has it.
- Several hosts in Sentinel can have the same address, such as a server and its
  website. All of them are named.
- **Name** is its name in Sentinel, or what it says it is, or else its name in
  DNS or Windows. Sentinel asks each private address once a day.
- **Maker** goes by the MAC address. **Hidden by the device**: it made its MAC
  address up, as phones do on Wi-Fi.
- Search takes a MAC address in any way of writing it, also a part of it.
- **Add host** and ticking several work as they do for neighbors.

## VPN tunnels

The site-to-site tunnels of a firewall, and who is told when one goes down. See
[VPN tunnels](vpn-tunnels.md).

## QoS and IP SLA

What a Cisco device drops in each class of traffic, and what it measures itself. See
[IP SLA and QoS](ip-sla-and-qos.md).

## Graphs

What is measured on the host, over the last hour up to a year. Drag over a
piece of a graph to look closer. See [Graphs](graphs.md).

## Inventory

What the device consists of: chassis, modules, power supplies, fans and optics,
with model, serial number and version, as far as the device tells. Parts that
were taken out stay in the list, marked **Gone**. **Export CSV** has everything
for a spreadsheet.

**Changes** lists what changed and when it was noticed, such as new software,
another serial number or an optic that was swapped. The first look at a device
is not a change.

## All data

Everything a device tells over SNMP, except its ports, or a server's
[agent](server-checks.md) reports: how it is now, and the lowest and highest of
the last 24 hours. Only what is **watched** can become a problem. **Watch** adds a
check for a value; **Open** shows its graph.

A number beside the tab says that something changed:

- **New**: it has something worth watching that was not there before, such as
  a second power supply. Watch it, or ignore it and say why.
- **Not there any more**: a check looks at something the device no longer has.
  Its problem is closed, and "SNMP answers" or "Agent reports" warns
  instead. Delete the check, or leave it: it starts again by itself when the thing is back.

## Check now and Tools

Only what fits the host is shown: a domain name has no SSH. What a host is
was chosen when it was added; change it with **More**, then **Edit**, under **Type**. A host
from before Sentinel asked is a device unless it was plainly something else.

When a host answers over SNMP and turns out to be something else, such as a
gateway added as **Device on the network**, its page offers to change the type.
**Keep it** hides the offer in this browser. Custom fields that the new type
does not have lose what was filled in.

| Type | On offer |
| --- | --- |
| Network device, UPS | Check now, Ping, Traceroute, SNMP test, Copy SSH command, Open SSH |
| Printer | Check now, Ping, Traceroute, SNMP test |
| Device on the network | Check now, Ping, Traceroute, Copy SSH command, Open SSH, Remote Desktop file |
| Website | Open website, Check now, Ping, Traceroute |
| Certificate, Port | Check now, Ping, Traceroute |
| Domain name, DNS record | Check now |
| Backup or scheduled job | None: the job reports in by itself |

A device that is on the [network map](network-map.md) also has **Show on map**. All but Check now and Open website are under **Tools**.

The Sentinel server does the checks, not your computer. The answer shows
at the top of the page.

| Action | What it does |
| --- | --- |
| Check now | Runs all of the host's checks right away. Needs the **Work on problems** permission. |
| Open website | Opens the page that is checked, in a new tab. |
| Ping | Sends 5 pings and shows how many came back and how fast. |
| Traceroute | Shows each router on the way to the host, with its answer times. A `*` is a router that did not answer, which is common and harmless. |
| SNMP test | Asks the device over SNMP and shows which credential it accepts. Shows for hosts that are read this way. Needs the **Edit inventory** permission. |
| Copy SSH command | Copies `ssh` and the address, for your terminal. |
| Remote Desktop file | Downloads a small `.rdp` file that opens Remote Desktop to the host. |
| Open SSH | Opens the SSH app of your computer, if it has one for `ssh://` links. |

Ping and Traceroute need the **Use tools** permission, and are written to
the audit log. They only go to the address stored on the host. **Open in Network
tools** below the answer leads to [more tools](network-tools.md) for this host.

If a traceroute stops before the host, that does not mean the host is down.
Firewalls often drop the packets it uses. Try Ping as well.

## History

Each list shows 50 rows at a time and scrolls inside its own box, so the page
stays short however much has happened. The newest is on page 1; use the page
buttons below a list to go further back.

- **Problems**: what went wrong, when it started and ended, and how often it
  was raised.
- **State changes**: every change of state, with what the check said. A
  dashed state was not confirmed yet: Sentinel was checking again to be sure.
- **Changes**: who changed the host, its settings or its services. Only
  people who may edit the host see this.

State changes are kept for a year; see [How long data is kept](data-retention.md).

## Settings

How often to check, how many tries before it is a problem, and so on. Each
value says where it comes from: the host itself, a rule, a folder, or the
default. **Change** sets a value for this host only; **Use the inherited
value** takes it away again.

**Why these values?** lists every rule that was looked at, and why it did or
did not match. See [Thresholds and settings](thresholds-and-settings.md).

## Edit, clone, pause, delete

These are under **More**.

- **Edit** changes the name, type, address, folder, host check, notes and links.
- **Plan downtime** keeps it quiet while you work on it; see [Planned downtime](downtime.md).
- **Clone** makes a new host with the same setup; see
  [Bulk edit and Clone host](bulk-edit-and-clone.md).
- **Install the agent**, for a server without one, shows the command that adds it to
  this host. See [Install the agent](install-the-agent.md#a-server-that-is-in-sentinel-already).
- **Pause** stops the checks for a while, **Disable** for good. You can say
  why, and everyone who opens the host reads it. **Turn on** starts them again.
- **Turn alerts off** keeps checking the host, but nobody is told about its
  problems.
- **Remove the agent** takes the [Sentinel agent](agents.md#remove-an-agent) off a server. The
  host and its history stay.
- **Delete** also removes its services, graphs and settings. Its past
  problems stay, see [Problems](problems.md#deleted-hosts). It cannot be
  undone.

See also [Hosts](hosts.md).

## When a part of a device is gone

Take out a power supply, a module or an optic, and Sentinel notices after three
polls. The problem of that part closes, as there is nothing left to be wrong, and
**SNMP answers** turns to WARNING with "Not there any more" and its name.

- Put it back, or a new one with the same name: its check starts again by itself.
- If it is gone for good, delete its check. That ends the warning.
