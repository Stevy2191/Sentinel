# Network tools

Task F3 of phase 4. Help: [network-tools](../../help/network-tools.md).

| Part | Where |
| --- | --- |
| API | `crates/sentinel-server/src/api/net_tools.rs`: `/tools/runs`, `/tools/makers` |
| Host page buttons | `api/tools.rs`: the same `begin()`, so they are runs with a history too |
| Running, limits | `crates/sentinel-server/src/tools/`: `mod` (registry), `job` (options), `run`, `found` (results), `targets` (whom) |
| Packets | `sentinel_probes::trace`, `sentinel_probes::ping`, `dns`, `tls` |
| Kept | `tool_runs` (migration 0150), `sentinel_store::tool_runs` |
| Page | `web/src/pages/NetworkTools.tsx`, `web/src/tools/` |

## A run

1. `begin()` checks the permission, the options (`job::job`) and the target (`aim()`),
   and writes to the audit log. A refused target is written there as well, as *Denied*.
2. `Tools::start` counts the limits, inserts the row as `running` and starts a task.
3. While it runs, `found` is in memory (`AppState.tools`) and `GET /tools/runs/{id}`
   reads it there. The page asks every 700 ms.
4. At the end, or when somebody stops it, the row gets `found`, a `summary` and its
   status. Rows that are still `running` when the server starts become `interrupted`.

Limits: 3 at once for one person, 10 for everyone, 30 starts a minute for one person,
180 seconds for a run. Rows are deleted after 90 days (`retention::apply`).

`ran_from` is always `server` now. Agents (phase 5) and switches (F4) add their own
values with a migration that changes its CHECK.

## Whom it may ask (#20)

`aim()` turns what was typed into one address, once. That address is checked, and the
same one is asked, so a name that changes in between does not get around the check.

- Hosts on which the caller has `tools.use`: always.
- Anything else: `tools.use` everywhere. This server itself (`127.0.0.0/8`, `::1`) is
  refused.
- Port and certificate checks connect to services, so anything else must also be in
  the setting `tools.targets` (`targets::Targets`), which only Administrators change.
- Never: `targets::never()`, for example link-local addresses with the metadata
  services of clouds.

The answer to "none of your hosts" does not say whether the host exists.

## Packets

Ping and MTR use ICMP datagram sockets, without privileges. The answers of routers come
from the error queue of the socket (`IP_RECVERR`). Linux allows these sockets for the
groups in `net.ipv4.ping_group_range`; Docker allows them for everyone in a container.
Where they are not allowed, `Packets::Icmp` falls back to UDP.

`round()` asks all steps of a path once, for MTR: first up to 30 hops, then as many as
the target is away.

## In the page

`realLoss()` in `tools.ts` marks loss at a step only when all later steps lose at least
half as much. The subnet calculator (`subnet.ts`) counts in the browser with `BigInt` and asks
nobody.

The demo data has one past run of each kind, in `web/e2e/demo-states.sql`.
