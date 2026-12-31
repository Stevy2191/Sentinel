# Parents found for you

Sentinel works out what each host is **reached through** from the links between
your devices. When a switch dies you then hear about the switch, not about
everything behind it: [one outage, one alert](one-outage-one-alert.md).

## When you add a device

Once a device answers, Sentinel asks it who its neighbors are and shows them under
**How it is connected**, with the port each is on:

| Choose | For |
| --- | --- |
| **Reached through** | What the device hangs on, usually one switch. Two for two uplinks |
| **Behind it** | What hangs on the device |
| **Leave out** | Neither, such as a second switch at the same level |

Sentinel fills in what it can tell. Where it cannot, choose what the device is reached
through: everything else is then behind it. A neighbor that is not in Sentinel yet can be
added in the same go.

For a device that is there already, open it and press **connections found** or **How it is
connected** in **Place in the network**. A device you just added shows its neighbors there
within a few minutes.

Sentinel only sees neighbors that a device reports over LLDP or CDP, or that are in its
MAC table. If nothing shows, turn LLDP on at the device, or set it by hand.

## The first device at a site

A cable does not say which of its two ends is in front. So Sentinel needs one device at
each site to begin with: the one through which everything else there is reached, such as
its firewall. Open it, press **How it is connected** and tick **This is the first device
at its site**. The rest of that site is worked out from there.

Where Sentinel's own server is, it can begin with what that is plugged into. **Admin >
System health** shows it under **Sentinel is plugged into**. When Sentinel runs in Docker
it usually cannot find out by itself: press **Choose** and pick the switch, or the host it
runs on. A site that is linked to that one needs no first device.

Until Sentinel knows one of the two, it fills nothing in by itself.

## What is filled in by itself

When both devices report the link between them, Sentinel sets the parent. On the
host, **Place in the network** then says **Found by Sentinel**. When the host moves
to another switch, its parent moves along. When Sentinel is not certain that it moved,
the parent stays and the new one waits for you: press **Correct** and it takes the place of
the old one.

A host with two uplinks gets two parents.

## What waits for you

The **Hosts** page says so when Sentinel is not certain. Press **Check**:

| It says | Why |
| --- | --- |
| Only one of the two reports the link | One of them does not speak LLDP or CDP, or it is turned off there |
| The switch has it in its MAC table | That is all there is to go by. A small switch between them would not show |
| The way to it is not certain | The link itself is, but something closer to Sentinel is not |
| Traceroute goes through it | No link leads to the host; this is the last router on the way to it |

Press **Correct** or **Wrong**, or **Accept all**. One you call wrong is not
proposed again. A wrong parent can keep an alert quiet, so when in doubt, leave it
waiting.

## Your own choice wins

Change **Reached through** on a host and its parents are yours: Sentinel no longer
adds, moves or removes any there. One that Sentinel found and you take away does not
come back.

What you say under **How it is connected** still moves along when a cable moves, unless
it is against what the links say: then it is your own choice too.

You need the **Edit inventory** permission for the lists, and **Manage settings** for
**Sentinel is plugged into**. That one covers every site, so people who are limited to some
sites do not see it.
