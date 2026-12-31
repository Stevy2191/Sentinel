# Where a host runs (developer notes)

Two sites can share a network. A server that fails over then keeps its address and stays up, in the folder of a
site it is not at. This finds out where it is.

Code: `migrations/0270_where_hosts_run.sql`, `sentinel_store::{whereabouts, moved}`,
`src/connections/{runs_at,whereabouts,leads}.rs`, `src/moved.rs`, `src/api/whereabouts.rs`. Tests:
`runs_at.rs` (the rules, no database) and `tests/whereabouts.rs`. User-facing:
`v2/help/running-at-another-site.md`. Not tried on real switches yet.

## Finding it

`connections::whereabouts::round` runs with the other work on MAC and ARP tables; no device is asked anything
more. With fewer than two sites that are apart it does nothing.

1. **Which hosts**: devices, UPSes and printers, so no network devices, websites or outside services, and nothing
   that has a MAC table itself (`store::movable`).
2. **Which MAC address**: the one that a router has for its address now, or those its agent reports. One that several
   hosts have counts for none.
3. **Which ports** have it (`store::sightings`), each with the site of its switch, whether the host is on the
   port itself, and the other site the port leads to (a circuit's `leads_to`, or a known switch there).
4. **`runs_at::ways`** finds ports that lead to another site though nobody said so, as with a provider in between:
   see below.
5. **`runs_at::look`** decides.

`host_sightings.since` is since when a port has a host without a break. `mac_stays.since` can't say it: a
station that is back within a day has never left there.

### Ports that lead to another site

A link without a neighbor looks like the port of a server: Sentinel only sees MAC addresses on it. **How many there are
says nothing.** The first version took the port with fewer stations for the closer one. A link that carries one VLAN had fewer than
a port of busy servers, so servers that never moved were told to run at the other end of it.

`ways` compares the whole MAC tables of two switches at different sites (`store::stations`), as far as both had a station
at the same time for ten minutes:

- **Behind a link are stations that the other switch has on several of its ports.** Behind a port of servers are
  only some that the other switch has on one, its own link back.
- **A switch has one way to another.** Once that is known, what it has on its other ports is on its side, and the port over there
  that has those leads here.
- When there is too little to say, the port counts as a place, but a host that its own site still has on its
  old port has not moved (`Both`).

`store::take_back` removes stays on ports that turn out to be such links, up to a week back, and those hosts are again where they were
before. Their problem ends in the same round.

### The rules

A host has moved when another site has it in two readings (`TWO_READINGS`), on a port it is on itself, while its last site does
not have it any more, or does not answer (`FRESH`, `NEXT_READING`), and it is up.

- A port of its last site that has it **since** it left is the way to where it is, not a second copy.
- Its own site and another at the same time: `Both`, no move. This is a test failover.
- A hypervisor's port has many stations and often no neighbor. The host counts as on it unless a switch or
  router is known on that port. Virtual switches that say they are bridges don't count, as they are hosts that can move.
- The first look prefers its own site. A host that was **never** seen at its own site is not away
  but in the wrong folder: `always_there`.
- A site inside another site is the same place (`Sites::same`).

### What is kept

| Table | What |
| --- | --- |
| `host_stays` | The sites a host ran at. The open one (`until IS NULL`) is now; `away` when that is not its own |
| `host_unclear` | Why nobody can say: `unread`, `behind`, `both` |
| `moved_groups` | The check of each pair of sites |
| `moved_problems`, `moved_hosts` | What a problem was about, also when it is over |

`away` follows the folder: move the host to the folder of the site it is at, and it is not away any more.

## Away and cut off

Without this a server that fails at the other site would be quiet, because its own site is down.
While a host is away:

- `parents_now` gives the switch it is seen on as its only parent. `host_parents` is not changed.
- `runs_within` puts it into the other site for `site_cut_off`.

`host_parent_states`, `root_problem`, `hosts_cut_off_by`, `cause_of` and `problems_held` go by these two.
**Use them, not `host_parents` and `folder_id`, for anything about reachability.**

## One problem for all that moved

`moved::round` follows each round. A problem needs a check, so each pair of sites has a service of kind `moved` on the first host
that moved, "Running at Annex". It is made and removed by Sentinel, like that of a
[redundancy group](redundancy.md). `Judge::moved` judges it: one try, severity High, no
second message when a host joins. The timeline gets `moved` and `moved_back`.

- `site.tell_moved` (inherited; `servers`, `all` or `none`) says which hosts count.
- The problem does not depend on the state of the host that carries it (`is_moved_check`).
- A host that is disabled or deleted hands the check to another.
- `moved::headline` makes the title from the output, "3 servers of HQ are running at Annex". The pages have the same
  rule in `movedTitle` (`web/src/problems/problems.ts`). Change both.

## API and pages

- `GET /hosts/{id}/whereabouts`, `GET /problems/{id}/moved`. A switch the caller may not see is null; hosts they may not see
  are left out.
- `runs_at` in `/status/hosts` and in maps, and the filter `away=true`.
- `host/WhereCard.tsx`, `problems/MovedServers.tsx`, `host/whereabouts.ts`. Browser test: `web/e2e/running-at.changes.spec.ts`.
- `moved_problems` and `moved_hosts` are left out of backups of the settings (`HISTORY` in `sentinel-backup`).

## Later

Nutanix and Proxmox can say it exactly (W7 of [the plan](../plans/later-where-a-server-runs.md)). They would give stays the same way,
and win over the switches while fresh.
