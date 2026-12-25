# Parents found for you

Sentinel works out what each host is **reached through** from the links between
your devices. When a switch dies you then hear about the switch, not about
everything behind it: [one outage, one alert](one-outage-one-alert.md).

## Tell Sentinel where it is

Everything is behind something as seen from Sentinel, so it has to know what its
own server is plugged into. **Admin > System health** shows it under **Sentinel is
plugged into**. When Sentinel runs in Docker it usually cannot find out by itself:
press **Choose** and pick the switch, or the host it runs on.

Until this is known, Sentinel fills nothing in.

## What is filled in by itself

When both devices report the link between them, Sentinel sets the parent. On the
host, **Place in the network** then says **Found by Sentinel**. When the host moves
to another switch, its parent moves along.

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

You need the **Edit inventory** permission for the list, and **Manage settings** for
**Sentinel is plugged into**.
