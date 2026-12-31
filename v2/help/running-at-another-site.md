# When a server runs at another site

Some servers can fail over: when HQ has a problem, they go on at a second site.
If both sites share a network, such a server keeps its address and is up again
after a short gap. Sentinel tells you that it moved.

## What you see

- **Running at Annex**, in yellow, beside the server's name on its page, in the
  Hosts list and when you click it on the network map.
- **Where it runs**, a card on the server's page: where it is now and since when, where it usually
  is, the switch and port it is seen on, and its earlier moves.
- **One problem for all of them**, such as *3 servers of HQ are running at Annex*, with the
  list. A server that follows later joins the list, without another message.
  The problem ends when the last one is back.

To list them, open **Hosts > Filters** and set **Running at** to **another site than its own**.

The server stays in its folder. The folder says where it belongs, who may see it and
who is told.

## What it needs

There is nothing to turn on. It works when:

1. You have at least two [sites](folders-and-sites.md#sites), and each server is in the folder of its own site.
2. Sentinel reads the switches at **both** sites [over SNMP](add-a-device.md). The switches are in the folder of the site they are at.
3. The server keeps its address when it moves.

Sentinel looks at which switch port has the server. A link between two sites has the servers of the other
end in its table too; Sentinel tells it from a server's port by comparing the tables of both switches. It needs two readings in a
row, so you hear of a move after about 10 to 15 minutes.

## Who is told

The problem is **High**, and your [actions](alerts.md) treat it like any other. When you plan a failover, plan
a [downtime](downtime.md) for the servers: the mark still shows, and nobody is told.

Only hosts whose category is **Servers** open a problem at first. To change that, set **Tell when it runs at another
site** on a folder, on a host or in a [rule](thresholds-and-settings.md):

| Value | What happens |
| --- | --- |
| Servers only | Hosts with the category Servers. This is the default |
| Every host | Any host that moves |
| No | Nobody is told. The mark and the card stay |

## If it fails while it is away

You are told, even while its own site is down. As long as it is away, Sentinel goes by the
switch and the links of the site it runs at.

If Sentinel itself runs at the site that fails, it has to fail over too. Nothing
is told while Sentinel is off.

## When Sentinel cannot tell

The card then says why, and nothing is marked:

| The card says | What to do |
| --- | --- |
| No switch that Sentinel reads there has it | Read the switches at the other site over SNMP |
| It is behind a switch that Sentinel does not read | Add that switch, or read it over SNMP |
| Two sites have it at the same time | Usual during a test failover, when a copy runs beside the real server. It goes away when the copy is off |
| Always seen at Annex | The server was never seen at its own site. If it belongs there, move it to that folder |

No card at all means that there is nothing to say: the server never moved, or no
switch has seen it.

It cannot tell when the server gets another address at the other site, or when a tunnel (VXLAN) joins the
sites.

This was not tried with a real failover yet. If yours looks wrong, check
[Find a device](find-a-device.md): it shows the switch port that has the server now.
