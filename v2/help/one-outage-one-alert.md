# One outage, one alert

When a switch dies, everything behind it stops answering. Sentinel tells you
about the **switch**, not about the forty things behind it.

## A host that is down

When a host is down, problems with its services are **symptoms** of that.
Nobody is told about them, and the problem of the host lists them. You do not
have to set anything up for this.

## Hosts behind other hosts

Tell Sentinel what a host is reached through: its **parents**. For a server
that is usually its switch, for a switch the core switch, for a branch office
the router there.

- When **all** its parents are down, the host is **Unreachable** instead of
  down. It gets no problem of its own.
- With two parents, such as two core switches, one that is up is enough: a
  host that then does not answer is down itself.
- A parent that is paused, disabled or has no check of its own is left out.
- A host without a check of its own, such as an [outside service](outside-services.md), can
  have parents too. Choose your firewall: while it is down, nobody is told that a website
  or a cloud service cannot be reached. Without a parent, each one is told.

Sentinel fills many of these in by itself, and shows the neighbors of a device when you
add it: see
[Parents found for you](parents-found-for-you.md).

To set this, open the host and press **Change** in **Place in the network**:
beside **Reached through** for its parents, or beside **Behind it** for
everything that hangs on this host, which is quicker for a switch.

Choose only what is **plugged straight into** the host. Sentinel follows the
chain: when a firewall is down, everything on the switch behind it is
unreachable too. So under **Behind it**, hosts that are already behind another
are not listed. For a host with two ways in, tick **Show hosts that are already
behind another**. Hosts that this one is reached through are never listed: they
cannot be behind it as well.

You need the **Edit inventory** permission on a host to set its parents.
A host cannot be behind itself.

For a site with more than one link, put the links in a
[redundancy group](redundancy.md) instead: when all of them are down, that is one
problem for the whole site.

## Services that need other services

A website may need a database on another server. Say so on the website's
page (**Depends on** > **Change**), and while the database is **critical** nobody is
told about the website.

For the VPN tunnels of a FortiGate, Sentinel finds the internet line by itself: see
[VPN tunnels](vpn-tunnels.md#when-the-internet-line-is-down).

## Hosts you do not want to hear about

Turn **alerts off** for a host, such as one in a lab: open it, then **More** >
**Turn alerts off**. It is checked and
counted as always, and can be a parent, but nobody is told about its
problems. Turn alerts on again and you are told what is broken at that time.

## What comes first?

Checks run at different times, so a server is often found down before its
switch. Sentinel then checks the switch **at once** and waits for the answer
before it tells anyone. That takes seconds; after 5 minutes without an answer
you are told anyway.

When the switch is back, everything behind it is checked again first. Only
what is **still broken then** is told.

See also [Downtime](downtime.md), for work you planned.
