# VPN tunnels

The page of a firewall has a tab **VPN tunnels** with every site-to-site tunnel the
firewall knows: up or down, where it goes and how much goes through it. The number beside
the tab says how many watched tunnels are in trouble.

Sentinel reads this over [SNMP](device-profiles.md) from a FortiGate. It does not show
tunnels of other makes yet, nor the VPN of single people who work from home.

## Read the list

| Column | Means |
| --- | --- |
| **State** | See below |
| **Tunnel** | Its name on the firewall. A click opens its check, with the traffic graph and the history |
| **Other end** | The public address it goes to. The host above it has that address, or tells of the same tunnel from its own side |
| **Networks behind it** | What is reached through it, as set up in phase 2. **Any** means that the routes decide |
| **Traffic, 24 hours** | In and out together |
| **In**, **Out** | At the last reading, seen from this firewall |
| **Since** | How long it has been up or down |

| State | Means |
| --- | --- |
| ✓ **Up** | Everything goes through |
| ▲ **Partly up** | Some of its networks are cut off. The line below says which, by name and network |
| ✕ **Down** | Nothing goes through, and somebody wants to know |
| **Down**, in gray | It is down and nobody watches it. That is normal for a backup, and for a tunnel that only comes up when something uses it |

## Be told when one goes down

Sentinel does not alert by itself, as it cannot know which tunnels are meant to be up all
day. Click **Off** in the column **Alerts** to turn it on; for all at once there is
**Alerts on for all** as long as none is watched.

A watched tunnel is a [service](services.md) of the firewall. **Down** is critical and
**Partly up** a warning; both open a [problem](problems.md) when they last. Click **On** to
stop: Sentinel keeps the history and the state goes on being shown.

A tunnel that was taken out of the firewall leaves the list. If it was watched, "SNMP
answers" on the firewall says that it is missing.

## When the internet line is down

Sentinel works out which internet line each tunnel runs over, from the public addresses of
both ends. While that line is down there is **one** problem, the one of the line. The
tunnels are listed under it as [symptoms](one-outage-one-alert.md), at both ends when both
firewalls are in Sentinel. Nobody is told about them. When the line is back, a tunnel that
is still down gets its own alert.

- **You need a check of the line.** Best is **SD-WAN line**: it asks through the line, so it
  sees a line that is dead behind a port that is up. The check of the port helps when the
  cable or the modem is gone. Without SD-WAN, a **link monitor** counts when it has the name
  of its port, such as `wan2`.
- **Several health checks on one line:** the line is only down when all of them fail.
- **Only tunnels that are down** count as symptoms. One that is **Partly up** gets through,
  so its trouble is its own.
- **A tunnel that goes to a wrong address** is not on the line, so it is told as before.
- A tunnel that had a fault of its own before the line went down is listed under the line
  too, and told again when the line is back.

The page of the tunnel's check shows what was found in **Depends on**, with the note
"Found by Sentinel". For a line that Sentinel cannot match, such as a link monitor with
another name, set it there by hand.

## A tunnel is down

1. Look at the other end first. If its firewall is down too, that is the cause.
2. If only the tunnel is down, both ends are reached, but do not agree: compare the phase 1
   and phase 2 settings, or see what changed last.
3. Some tunnels come up with the first packet. A [ping](network-tools.md) to a host
   behind it wakes them.

## There is no such tab

It shows up once the firewall has told of a tunnel, a few minutes after SNMP is set up.
If it stays away, check that **SNMP answers** is OK, and that the SNMP user on the FortiGate
may read the VDOM the tunnels are in.
