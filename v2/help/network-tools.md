# Network tools

**Tools > Network tools** asks questions from the Sentinel server: does it answer,
which way do packets go, what does DNS say. Ping and traceroute can also run on a
switch or a firewall. Results show up while a tool runs, and are
kept for 90 days.

It needs the **Use tools** permission.

## Run a tool

1. Choose a tool at the left.
2. Type a host in Sentinel, an address or a DNS name.
3. **Run**. **Stop** ends it early and keeps what it found.

**Copy as text** is for a ticket or an email. The address of the page leads to the
result, so you can send it to others who may use the tools.

| Tool | Good for |
| --- | --- |
| Ping | Does it answer, how fast, how much gets lost. **Jitter** is how much the time changes from one ping to the next; calls suffer above 30 ms |
| MTR | Where on the way packets get lost: every step, asked again and again |
| Traceroute | The routers on the way, once |
| DNS lookup | What DNS says now: A, AAAA, CNAME, MX, NS, PTR, SOA, SRV and TXT, from the server you name |
| Port check | Which TCP ports are open: `22, 80, 8000-8010`, or `common` for the usual ones. At most 1,024 at once |
| Certificate | What a TLS server shows: names, days left, who signed it, and why it is not trusted |
| Subnet calculator | Mask, first and last address, and how to split a network. IPv4 and IPv6 |
| MAC address maker | Who made a device; up to 200 addresses at once |

## Ping from a switch or a firewall

The way from a phone VLAN can be broken while the Sentinel server reaches everything.
To see it from there, choose the device under **From**, for ping and traceroute.

- **VLAN or port** is the address of its own that the device asks from. With the one of
  the phone VLAN, you ask from the phone VLAN. Without a choice, the device decides.
  Sentinel lists the addresses it read over SNMP.
- A device is listed when Sentinel knows its **Configuration system** and has an
  [SSH credential](ssh-sign-in.md) for it. Copies of its configuration may be off.
- At most 30 pings at a time, one after the other, and IPv4 only.
- A device does one thing at a time for Sentinel: while its configuration is copied, a
  ping waits.
- Some old switches refuse to trace from a chosen address. Leave **VLAN or port** alone
  there.

**What … answered**, below the result, shows what Sentinel typed and what the device
said, word for word. When Sentinel cannot read an answer, it says so and opens this text.
**Copy as text** then has it too, for a report of the problem.

If a Cisco device says that the command is not allowed, see
[Ping and traceroute](ssh-sign-in.md#ping-and-traceroute).

## Read a path

- **Loss at one step alone is harmless.** Many routers answer only some of these
  packets, and still pass on all the others. Sentinel marks loss with ✕ only when every
  step after it loses about as much or more.
- **No answer** at a step means that the router keeps quiet. The way goes on after it.
- When the target does not answer, choose the other kind under **With**: some firewalls
  drop pings, and others drop UDP.

## Read a port check

| State | Means |
| --- | --- |
| ✓ Open | A program accepts connections |
| ✕ Closed | The device is there, and nothing listens on this port |
| ? No answer | A firewall drops the packets, or nothing has this address |

What a port is **usually** for is the common use of its number. Sentinel does not look
at what really answers.

## What tools may ask

| | Hosts you may use tools on | Anything else |
| --- | --- | --- |
| Ping, MTR, traceroute, the server of a DNS lookup | Yes | Needs *Use tools* on all hosts |
| Port check, certificate | Yes | Also needs the target under **Admin > Settings > Network tools** |

An Administrator lists addresses, networks and names there, such as `10.20.0.0/16` or
`*.example.org`. The list is empty at first, so that nobody can scan other networks from
your server. A few addresses are never asked, such as those by which cloud servers hand
out their secrets.

One person can run 3 tools at once, and everyone together 10. A run takes at most
3 minutes. Each start, and each one that was refused, is in the
[audit log](audit-log.md), with the device it ran on.

## History

**History** lists past runs, the newest first. People who may use tools on all hosts see
the runs of everyone, others their own.
