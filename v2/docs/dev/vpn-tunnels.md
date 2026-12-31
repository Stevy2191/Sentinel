# VPN tunnels

Task F6 of phase 4. Help: [VPN tunnels](../../help/vpn-tunnels.md).

| Part | Where |
| --- | --- |
| Reading | `devices/tunnels.rs` in `sentinel-server`, `built_in: fortinet_tunnels` in the profile `fortigate` |
| Store | `sentinel_store::tunnels`: `list`, `peers`, `traffic` |
| API | `GET /api/v2/hosts/{id}/tunnels` (`api/tunnels.rs`) |
| Tab | `web/src/devices/TunnelsTab.tsx`, `tunnels.ts`, `watching.ts` |

## What a FortiGate tells

`fgVpnTunTable` (FORTINET-FORTIGATE-MIB, 1.3.6.1.4.1.12356.101.12.2.2) has a row for each
phase 2, without the dial-up ones. People call the phase 1 "the tunnel", so all rows of
one phase 1 are one tunnel here: `Up`, `Down`, or `Up, but not for …` with the phase 2
that are down and the network behind each: `phones (10.20.44.0/24)`. One that is called like
the tunnel itself is told by its network alone.

The status, and the bytes in and out, are read at every poll; names, addresses and
networks every 10 minutes or when the rows change. A device without tunnels is only asked
every 10 minutes. The counters begin again when a tunnel is built anew: that reading has no
rate, instead of a wrong one.

## Where it is kept

There is no table of its own. By name of the phase 1 (`instance`):

| Metric | What | Kept |
| --- | --- | --- |
| `tunnel_state` | The state in words | `device_values`; the check looks at this one |
| `tunnel_in`, `tunnel_out` | Bits per second | `device_values`, and as series of `@device` |
| `tunnel_gateway`, `tunnel_local`, `tunnel_networks` | Addresses | `device_values`, as text |

The check is the ordinary one of a device value (`part: health`, `metric:
tunnel_state`). It has no numbers of its own, so `status::check_series` gives its page the
traffic series.

## Who is at the other end

`peers` takes a host whose address is that of the gateway, or one that tells of the same
tunnel with both addresses the other way around. Nothing else, such as a name that looks
alike, counts. A host outside the person's sites is left out.

## The line below

Migration 0280, `sentinel_store::lines`; tests in `tests/telling.rs`. `line_links` says which
check needs a line and which check tells of that line. The view `service_links` has these rows,
with `line_id`, so causes, waiting and the check for loops work as for any dependency
([one-outage-one-alert.md](one-outage-one-alert.md)).

`lines::refresh` runs with every `downtime::tick` (15 s) and only writes what changed.

- **This end:** the port of the same host with `tunnel_local` as its address.
- **The other end:** the port of another host with `tunnel_gateway` as its address. A private
  address is used at many places, so then that host has to tell of the same tunnel.
- **Checks of a line:** `sdwan_line_state` whose label ends with the name of the port,
  `link_monitor_state` that is called like the port (the MIB does not say which port one is
  for), and the check of the port.
- **A line that is down can lose its address** (DHCP, PPPoE). What was found stays while the
  tunnel keeps its addresses and the port has lost its own.
- The port explains the health checks of its line, and the first health check the others. An
  SD-WAN health check through a tunnel depends on the line as the tunnel does.

`line_is_down` is asked before a line counts as a cause: its port is down, or at least one
health check fails and none gets through. The check that needs the line has to be CRITICAL itself: a
tunnel that is partly up has a fault of its own.

## Offered, not recommended

Whether a tunnel should be up all day cannot be read, so nobody is alerted until somebody
turns it on. For the same reason a tunnel that is down without a check is gray and says
just "Down". SNMP does not say that a tunnel is a standby.

## Not done

- Cisco (CISCO-IPSEC-FLOW-MONITOR-MIB): its rows live only as long as a tunnel is up and
  have no name, so "down" has to be told by a row that is gone.
- IPv6 gateways: this table has IPv4 addresses only.
- It was written from the MIB and tried with the test agent, not with a real FortiGate.
