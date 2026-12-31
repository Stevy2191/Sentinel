# Links of a site and redundancy (developer notes, phase 3 F)

## Circuits

Code: `migrations/0076_circuits.sql`, `sentinel_store::circuits`,
`src/api/circuits.rs`. Tests for all of this: `tests/redundancy.rs`.

A circuit is an internet line or a link to another site. It belongs to a
**site** (a folder with `is_site`) and has what people need when it is down:
provider, circuit or account number, phone number, what was ordered.

- **Its state is never stored.** It is that of the port it is plugged in:
  `up`, `down`, `off` (turned off on the device) or `unknown`. A port says
  nothing while its device is down or does not answer over SNMP, so then it is
  `unknown`, not the last that was seen.
- **Speed**: what was ordered, else that of the port. `load_pct` is the busier
  direction. In is toward the site, as the port is on the site's own device.
- **`leads_to`** is the site at the other end, or `NULL` for the internet (migration 0102). It is
  written down at one end only, and draws a line on the [map of the sites](network-map.md#the-organization-view-c4-d2).
- **The port can be on a device of another site**, such as the core switch at the
  other end. Who may not see that device gets `port_hidden` instead of its name,
  and the port stays when that person saves something else.
- Reading needs the site in one's scope, changing it `inventory.edit` everywhere, as
  for the site itself. A folder that stops being a site keeps its circuits; they are
  back when it is one again.

### Pages

`web/src/pages/Sites.tsx` (`/sites`) and `SiteDetail.tsx` (`/sites/:id`); circuits and groups in
`web/src/sites/`. How a site is comes from `GET /surveillance`, the same as on the
TV wall. Speeds are typed in Mb/s and kept in bit/s. Browser test:
`web/e2e/sites.changes.spec.ts`.

## Redundancy groups

Code: `migrations/0077_redundancy_groups.sql`, `sentinel_store::redundancy`,
`src/redundancy.rs`, `src/api/redundancy.rs`. User-facing:
`v2/help/redundancy.md`.

A group has 2 to 20 members (a circuit, a port or a host, each primary or
backup) and one **service of kind `group`** that carries its problem, so telling,
downtime, rules and history work as for any check. It sits on the device of the
first primary member. When that host is deleted, the next look puts it on another
(`settle_check`), and its history starts again. Only the group changes or deletes it
(`ServiceError::FromGroup`).

- **Looked at every 15 s** (`redundancy::tick`), from what the devices said
  already; nothing is asked. A new state needs 3 looks before its problem opens, or
  gets another severity, through `Judge::group`.
- **Unknown is not down.** While a device does not answer over SNMP its ports are
  `unknown`; the group keeps its last state with `known = false`, and nothing opens
  or closes. A device that is DOWN has all its ports down.
- **The severity is that of the state** (`one_down`, `on_backup`, `all_down`), not of
  a rule. `NULL` for the first two: the check stays OK, and only the group's state
  says it.

- **Which way traffic goes** counts too: when the default route goes out of a backup
  that is up (`interfaces.default_route`, from the full look at the ports), and not
  of a primary that is up, the group is `on_backup` though nothing is down.
- **`route_to`** (phase 4, B4; migration 0103, `src/redundancy/route.rs`) is an address or
  name on the other side. It is traced every 60 s, and `store::on_the_way` finds the
  members on the way: a port by its own address (`interface_addresses`, from
  `ipAdEntIfIndex` at the full look) or a neighbor in the ARP table on it, a host by any
  address of it. `redundancy_members.on_route` then takes the place of `default_route` in
  `Member::way_out`; the rest of the group works as before.
  - The address itself is no router, as it answers whichever way leads there.
  - When the members differ from the last look, a second trace is made at once, and both
    count together, so that traffic shared over two lines is not "on the backup".
  - Without a member on the way, after an error, and after 10 minutes without a trace, the
    default route counts again.
  - Tested with made-up hops (`tests/redundancy.rs`), not on a real network yet.

### A site that is cut off

`cuts_off` names a site. While the group has an open `all_down` problem:

- `site_cut_off(host)` is true for every host in that site or below it, so
  `host_cut_off` is too and its DOWN becomes UNREACHABLE.
- `root_problem(host)` is the group's problem, or that of the device which causes
  it (`redundancy_cause`): all its members that are down are on that device.
- A problem of a member port or host is a symptom of the group's
  (`cause_of`).
- **Order does not matter** here either. A host problem in such a site waits
  (`problems_held`) while the group is `pending` or its devices were not asked since
  the problem began; `redundancy_awaited` names those, and the scheduler asks them
  at once. After `WAIT_AT_MOST` people are told anyway.

## What a device says itself

The profiles have checks for which way traffic goes (`usual` and `lost`,
[device-profiles.md](device-profiles.md)). They need no group and no settings.

| Check | From | A problem when |
| --- | --- | --- |
| Default route | `inetCidrRouteTable` or its two older forms (`roles::way_out`), when `ipForwarding` is on | It goes elsewhere than usual, or there is none |
| BGP neighbor | BGP4-MIB, IPv4 | It is not established, or not listed any more |
| OSPF neighbor | OSPF-MIB | It is not full (or 2-way), or not listed any more |
| VRRP group, HSRP | VRRP-MIB, VRRPV3-MIB, CISCO-HSRP-MIB | The router has another role than usual |
| Unit in charge | FortiGate: the serial number of the unit that answers for the pair | It is the other unit |

- **What is usual** is what the check saw first, kept in `params.usual`. Saving the
  check without it (`PUT /services/{id}`) makes the next poll write down what is there
  then: "this is how it should be from now on". A clone of a host starts anew.
- **The next hop** is part of the default route only when its address is private.
  A provider's changes by itself. A FortiGate numbers such routes (`0.0.0.1`); versions
  before PR 445 kept "wan via 0.0.0.1" as usual, which counts as "wan" (`without_numbers`).
- Bundles that miss a port and the sync of a FortiGate pair have their own checks
  ([devices.md](devices.md#port-checks)).
- **In the web app:** `UsualCard` (service and problem page) shows `params.usual` and has
  the button that saves without it; `GroupCard` shows the parts of a group, from
  `GET /redundancy/{id}`. `in_use` follows the default route, as the state does.

Not covered: BGP over IPv6, and SD-WAN rules of a firewall, which are in no
standard table.
