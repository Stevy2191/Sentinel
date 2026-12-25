# Graphs

Everything Sentinel measures can be drawn over time: a port's traffic, a
temperature, how long a website takes to answer.

## The graphs of one host

Open the host and choose the **Graphs** tab. A device shows its processor,
memory and temperature, its six busiest ports and its checks. A host that is
not read over SNMP shows what its checks measure.

**Open in Graphs** takes one of them to the Graphs page, where you can add
more to it.

## Look closer

- **Drag** over a piece of a graph to zoom in. On the Graphs tab, the other
  graphs follow, so you see what happened at the same time. **Zoom out** takes
  you back.
- Point at a graph to see the numbers at that moment.
- Red is a problem on one of the hosts, gray is planned downtime.

The further back you look, the fewer points there are: every reading up to 6
hours, then averages of 5 minutes, of an hour, and of a day. The lowest and
highest numbers stay exact.

## The Graphs page

1. Open **Visualize > Graphs** and pick a device. Its most useful graphs show
   right away.
2. Click a port, or something else on the left, to see it alone. Find a port by
   its number or its description. A port that is open also offers its errors,
   packets and optic. **More** holds what is rarely needed.
3. To compare, press **+** beside anything else. **‹** goes back to the list of
   devices, so you can add something of another one. A graph holds up to 8
   lines; **✕** takes one out.
4. Choose how far back, or **Custom** for exact times.

Values with different units, such as percent and degrees, get a graph each,
one above the other.

**Look** has these choices:

| Choice | What it does |
| --- | --- |
| **Draw as** | Lines, or lines with the area below them filled |
| **Left axis** | From 0, so that a small wobble looks small. From the lowest value shows small changes better |
| **Stack the values** | Each on top of the others; the top edge is the total |
| **Show the total** | One more line for all of them together |
| **Show problems and downtime** | The red and gray behind the lines |
| **Compare with the time before** | The same length of time just before, as dashed lines: this week and last week |

The **95th percentile** below the graph is what many internet providers bill
by: 95 percent of the time, the 5-minute average was at or below it.

## Save and share

**Save as…** keeps the graph under a name. Only you see it, unless you check
**Share with everyone**, which needs the right to edit hosts. People see only
the values of hosts they may see.

After changing a saved graph, press **Save**. **More** renames, shares or
deletes it. An administrator can also change what others share.

The address of the page holds everything you see, so you can also send
someone the link.

**Export** gives you a picture for a report, or a table for a spreadsheet. The
times in the table are UTC.
