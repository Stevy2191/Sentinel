# Latency

**Visualize > Latency** shows how your internet lines, sites and services answer, all
day long. Sentinel sends 20 pings a minute to each target, spread over the minute, and
draws them as a band. A line that is slow or loses packets now and then shows up here
long before it goes down.

## Read the band

| What you see | Means |
| --- | --- |
| The band | From the fastest to the slowest ping. A narrow band is a steady line; a wide one makes calls stutter |
| The line in it | The typical ping: half are faster, half slower |
| Red at the bottom, ✕ | Pings that got no answer |
| A hole | Nothing came back, or nothing was measured |

**Jitter** is how much the time changes from one ping to the next. Calls suffer above
30 ms.

Click a target for the large graph. Point at it for the numbers of a moment, and drag
over a part to look closer. **MTR** opens the [network tools](network-tools.md) and
shows where on the way packets get lost.

## Add a target

1. **+ Target**, then choose the host it belongs to.
2. Leave **Ping another address** empty to ping the host itself. For something outside,
   such as your provider's router, choose your firewall and enter the address there. You
   can also type the address in the search box and press **Ping … anyway**; it still needs
   a host to be shown on.
3. **Shows this circuit** puts the name of a line from the page of a
   [site](sites.md) next to the target.
4. **Add target**. The first minute shows up a little later.

A target is a [service](services.md) of the kind **Latency**. You also find it on the page
of its host, and you can pause it or put it in a downtime there. **Change** and **Delete**
are in the list of targets and on the target's page; deleting one also deletes what it
measured.

An address outside your network should be one you may ping all day: the router of your
provider, or a server of your own.

## Alerts

| Setting | Default |
| --- | --- |
| Warning at a loss of (`warn_loss_pct`) | 10 % |
| Critical at a loss of (`crit_loss_pct`) | 50 % |
| Warning when slower than (`warn_rtt_ms`) | 100 ms |
| Critical when slower than (`crit_rtt_ms`) | 500 ms |

The time that counts is the typical one, so one slow ping never alerts. **Change** below
the graph sets the limits of one target. As with every check, it has to be bad several
minutes in a row before a [problem](problems.md) opens.

## What is kept

Five numbers a minute, not every ping: fastest, typical, slowest, jitter and loss. How
long is set in [Data retention](data-retention.md). Beyond the last few hours the graph
shows longer steps; the fastest and the slowest ping of each step stay in it.

A target always runs once a minute; a check interval set on a folder does not change
that. If you have more than 500, raise `scheduler.concurrency_latency`
([check scheduling](check-scheduling.md)).

"Sentinel may not send pings" is explained in
[Ping and port checks](ping-and-port-checks.md).
