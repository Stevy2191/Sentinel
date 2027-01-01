# The page of a port

Everything about one port of a switch, router or firewall. Open it by clicking
a port: in the **Interfaces** tab of the host, on its front panel, or under
**Busiest ports** and **Neighbors**.

At the top is what goes through it now, in bits per second and in percent of
its speed, and how many packets are lost to errors and discards.

## Traffic

Choose how far back to look, up to a year, or drag across the graph to look
closer. **Show** changes what is drawn:

| Choice | What it is |
| --- | --- |
| **Bits per second** | What came in and went out |
| **Percent of its speed** | The same, compared with the speed the port has now |
| **Errors and discards** | Packets that arrived broken, and packets the device had to drop. Errors often mean a bad cable or optic, discards a port that is too busy, all the time or in short bursts |
| **Packets per second** | Normal, multicast and broadcast packets, for ports that are read often |
| **Light of the optic** | How much light the optic gets and sends, in dBm. Closer to 0 is more light: -20 is much less than -5 |
| **Temperature of the optic** | How warm it is |
| **Power over Ethernet** | The watts the port gives to what is plugged in |

The last three only show for ports and devices that measure them.

Uplinks, internet ports, servers and every port with alerts are read each time
the host is checked. All other ports are read every 5 minutes.

## Optic

For a fiber port with an optic that measures itself: the light it gets
(**Light in**) and sends (**Light out**), and its temperature. Next to each is
the range its maker calls fine, when the device tells it. EdgeSwitch and other
switches with Broadcom's software do not tell the range.

Some optics leave it out on other switches too. When the switch says what kind
of optic it is, such as 10GBASE-LR, Sentinel then uses the least light that kind
is made for, and says so: **Its type needs -14.4 dBm or more**. That is a figure
from Cisco's data sheets, not something the switch reported.

| What you see | What to look at |
| --- | --- |
| **Light in** is too low or **None** | A dirty connector, a bend or break in the fiber, or trouble at the other end. Look at **Light out** there |
| **Light out** is too low | This optic is wearing out |
| **Light in** is too high | A strong optic on a short fiber. It may need an attenuator |

A port with alerts warns when a value is beyond its range. It is read every
5 minutes. For an optic with several lanes, the darkest and the warmest lane
count.

## Power over Ethernet

**Details** shows whether the port gives power, and how much. The **PoE** column
of the **Interfaces** tab shows it for all ports. A port with alerts warns when
the switch reports a fault, such as a short circuit or a device that wants more
than the port may give. The watts need a switch from Cisco, HP or Aruba. Others
may only tell on or off, or nothing at all: UniFi switches keep it to their
controller, and an EdgeSwitch does not tell it over SNMP either. Then the column
is left out. For an EdgeSwitch, the watts are in its own command line:
`show poe status all`.

## Kinds of errors

Shows when the port had errors in the last 24 hours: which kinds, how many
packets, and what is usually behind each. A port without errors doesn't have it.

| Kind | What is usually behind it |
| --- | --- |
| **Symbol errors** | The signal itself is bad: weak light, a dirty connector, a bent fiber or a failing optic |
| **CRC errors** | The packet was damaged on the way: a bad cable, connector or optic, or interference |
| **Too short** | Often collisions, when one end runs at half duplex. Only Cisco switches tell this |
| **Too long** | The other end sends larger packets than this port takes (MTU) |
| **Late collisions** | One end runs at half duplex and the other at full, or the cable is too long |
| **Lost in the switch** | The packet arrived well, but the switch could not take it in |
| **Other** | The switch counts them as errors and does not say which kind |

The numbers are the switch's own, read every 5 minutes. The causes are what is
common, not something the switch reported. Which kinds are counted differs by
switch, and one packet can count as more than one kind, so the kinds don't
always add up to the errors in the graph. Some switches don't tell kinds at all.
**Show** at the top of the page draws them over time as **Kinds of errors**.

## By month

| Column | What it is |
| --- | --- |
| **95th in**, **95th out** | 95 percent of the time, the 5-minute average was at or below this. Many internet providers bill by the higher of the two |
| **Total in**, **Total out** | How much went through, counted in thousands as providers do: 1 GB is 1,000 MB |
| **Measured** | How much of the month Sentinel measured. The totals are those of that time, so with 90% the real total is higher |

Sentinel keeps this for the last 12 months. A month begins at midnight in the
time zone of the host, which its folder or site can set (see
[Folders and sites](folders-and-sites.md)). Your provider may use another time
zone or count a little differently, so expect small differences to a bill.

**Several ports together**, such as two internet lines on one contract: in the
**Interfaces** tab, tick up to 12 ports and choose **Traffic by month**. They
are added up for every 5 minutes before the 95th percentile is taken. A bundle
already counts what its ports carry, so ports in a bundle you ticked are left
out.

## Role and alerts

**Role** is what the port is for, such as a server or an uplink. Sentinel does not
guess it: it is empty until you choose one. You can then filter by it in the
**Interfaces** tab, and use it in [thresholds](thresholds-and-settings.md).

**Alerts** says whether you are told when the port is in trouble. Ports that lead
to a switch, router or firewall, or to the internet, have alerts by themselves.
**Turn on** adds a check for any other port. Its thresholds, and where each one comes from, then show
on this page too. For a port in a bundle, the check of the bundle speaks.
