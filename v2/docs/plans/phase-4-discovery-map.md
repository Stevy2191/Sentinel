# Phase 4 build plan: discovery, the network map and the move from v1

Status: **agreed by the owner** (2026-12-24), with the suggested answers to
all choices. Building started on 2026-12-24 with the owner's go; pull
requests merge by themselves once all checks pass, as in phase 3. It was
written while phase 2 was being built and before phase 3 was started, so it
gets a small update then: tasks marked **†** depend on what that testing
shows (see "What to check again after phase 3"). Source of truth for scope:
`v2/docs/plan.md` (phase 4 row) and the phase 4 rows of
`v2/docs/feature-list.md`. It builds on
[phase 3](phase-3-network-snmp.md) and [look-ahead.md](look-ahead.md).

**What you get:** Sentinel finds what is on the network and proposes it. It
draws the network by itself, tidy and up to date. It tells you which port a
device is plugged into, keeps every switch's configuration, and backs itself
up. Then it takes over from v1.

**Exit criteria (from the plan):** the v1 production database migrates on a
copy with zero lost hosts, ports or sites; the automatic maps match the real
network for every site; v2 replaces v1. Added here: the layout test finds no
overlap in 1, 10 and 100 sites (up to 500 devices) or in 10,000 random
networks, and a backup is restored on a second machine. As in every phase,
every page has its Help article, a security review is done, and the owner
signs off.

## How to work this plan

Same rules as phase 1 (`phase-1-core-model.md`, "How to work this plan").
The differences:

- Branches are `p4/<task-id>-<short-name>` and PR titles start `P4-XX:`.
- Merging without asking was agreed for phases 1 and 2 only. Ask the owner
  again before the first merge of phase 4.
- Migrations: take the next free number (`ls v2/migrations | tail -1`) and
  claim it in the PR title or the thread first.
- Recordings of real devices, and drawings of real networks, pass phase 3's
  scrub tool first. **A map of a real site never goes into the repo**, a PR
  or a screenshot, not even with the names removed.

Statuses: `todo`, `in progress (PR #n)`, `done`, `dropped (reason)`.

## Two test rounds

This is the largest phase so far. The owner tests it (choice 1)
in two rounds, each signed off by itself.

| Round | What | Tasks |
| --- | --- | --- |
| **4A. Know the network** | Discovery, the network map, Find a device, config backup, network tools, address use, latency | A to G |
| **4B. Move in** | Backups and restore, Active Directory, Linux packages, the move from v1 | H to J |

Sentinel's own backups (H1 to H3) depend on nothing in 4A. Build them first,
next to the map: the homelab install has no built-in backup until then.

## What phases 1 to 3 already give us

- Sites with networks (`CIDR[]`), circuits and redundancy groups; folders
  above sites; hosts with parents, "one outage, one alert".
- Ports with an id that never changes, port roles with the reason, link
  bundles, LLDP and CDP neighbors with both ends and when they were last seen.
- Device profiles, credentials tied to folders, and detection of one device
  at a time (Add host).
- Ping and traceroute on the host page (`sentinel-probes/src/{icmp,trace}.rs`).
- Live updates and TV mode.
- v1's tested logic in `backend/internal/{l2,sitemap,nettools,toolruns}` and
  `backend/internal/services/{site_map_*,endpoint_service,backup_*}.go`. Port
  the test cases along with the logic. `docs/superpowers/plans/2026-10-19-site-maps-followups.md`
  lists what was left wrong in v1's map; do not carry those over.

## The network map: what "rock solid" means

The owner's top priority. These are promises, and each is a test.

| # | Promise |
| --- | --- |
| 1 | **No box touches another.** Devices, site frames, group boxes, notes and tier names keep at least 16 px between them |
| 2 | **No label covers anything.** A link label sits on its own line, in space that was reserved for it. If there is no room, the label is left out and shows on hover; it never overlaps |
| 3 | **No line runs through a box, a label or a note that is not its own.** Lines may cross, but never run on top of each other. The one exception is drawn on purpose: links from one switch to the row below may share a trunk, which takes the color of the worst of them, while the last piece to each box has its own |
| 4 | **The same network gives the same picture**, whoever looks and in whatever order the data arrived |
| 5 | **Things stay where they are.** A changed state, a new device or a missing one moves nothing else. When a site has no free place left, its frame grows and the sites next to it shift; nothing changes order |
| 6 | **What you pinned stays pinned**, and automatic boxes go around it. A box dropped on top of another goes to the nearest free place |
| 7 | **Trouble is never hidden.** A folded group with a device down turns red and says "1 down". It does not unfold by itself, because that would move the rest |
| 8 | **A guess looks like a guess.** Every link says how it was found; one worked out only from address tables is dashed with a "?" |
| 9 | **A device that is down keeps its links.** It cannot report its neighbors, so its links are drawn broken instead of disappearing |
| 10 | **An old picture looks old.** Links without fresh numbers turn gray and say how old they are |

### How it keeps them

- **The layout is calculated on the server, in Rust, in its own crate
  `sentinel-map`** with no database or network code in it. The browser only
  draws. Everyone sees the same map, positions are stored once, and
  thousands of networks can be tested in seconds.
- **Overlaps are impossible by construction, not repaired afterwards.**
  1. Tidy up: bundles become one link with a count, a firewall pair or a
     switch stack becomes one group, and the rest of a long row becomes
     "+ N more".
  2. Give each device a row: internet, edge, core, distribution, access. The
     Role tag and port roles decide, then the distance from the edge. One
     lane per site.
  3. Put each box in a slot of a grid. Every slot has free space on all sides
     where only lines may go.
  4. Run lines only through that space, each on its own track. The space is
     made as wide as the tracks and labels in it need.
  5. Check. A separate checker, which shares no code with the layout, tests
     promises 1 to 3 on the result.
- **A fallback that cannot fail.** Should the checker ever find a fault in a
  real network, Sentinel shows a plain grid of boxes per site instead,
  says so on System health, and offers a file with the shape of the network
  (no names, no addresses) for a bug report. A wrong picture is never shown.
- **Pins are kept inside their site's frame**, so a frame can move without
  breaking them. v1 mixed saved and automatic places on one plane, and that
  is how boxes could end up on top of each other.
- **Box sizes are fixed per kind of device.** A longer name is shortened,
  with the full name on hover, so a rename never moves anything.
- **Why not a ready-made layout library?** [ELK](https://github.com/kieler/elkjs)
  is the best known one. It calculates positions for a whole drawing
  at a time, and its page makes no promise about things staying in place or
  labels staying clear, which is half of the list above. Our network has a known shape (rows and lanes), which makes our own
  layout smaller than the code needed to keep ELK in line. If A3 shows it
  cannot meet the promises, ELK is the way back.

### Three views, one engine

| View | Shows | Layout |
| --- | --- | --- |
| **Organization** | One box per site, with its main switch and number of devices, and the links between sites | The main site in the middle, up to 16 sites around it. More sites than fit are set in rows below the main site with shared trunk lines, because a ring of 100 boxes cannot be read |
| **Campus** | Several sites side by side, such as HQ, Annex and Data center, or production and DR | Rows by role, a frame per site. Any folder that holds more than one site has one |
| **Site** | One site | The same, one frame |

Double-click goes in, the path at the top goes back out. Every box leads to
its host page and front panel, every link to its two ports. That covers the
"drill-down" row: geographic map, site, device, front panel, port. Racks stay
in Rackpath.

**On the map:** routers, firewalls, switches and the internet. Access
points, servers and hypervisors are a count on their switch, and can be
switched on. PCs, phones and printers are never boxes; Find a device answers
for those.

**People limited to some sites** see those sites. A link that leaves them
ends in a box "Another site", without a name, count or state.

## Other decisions for this phase (change them here, in a PR, if wrong)

### Finding things

- **Discovery proposes, a person accepts.** Nothing found by a scan is
  monitored until accepted, except by an auto-add rule someone made.
- **A scan reaches only the ranges it was given.** Neighbor crawl follows
  links into those ranges and no further. At most a /16 per scan, with a
  limit on packets per second.
- **A scan does not hand out passwords.** Trying a credential on an unknown
  address gives a community string to whoever is listening there. Only
  credentials checked for that scan are tried, SNMPv3 first; choosing v1 or
  v2c says what the risk is. Phase 3's folder limits still count.
- **One device is one proposal.** A router answers on every one of its
  addresses. Proposals are matched on serial number, chassis address and the
  device's own list of addresses, before the address that was scanned.
- **Hardware addresses come from the routers' ARP tables**, not from an ARP
  scan: in Docker, and beyond its own subnet, Sentinel cannot see them any
  other way. The page does not promise an ARP scan.
- **IPv6 is not scanned** (the ranges are too large). IPv6 neighbors found on
  devices are shown.

### Parents ("one outage, one alert" without setup)

- **`host_parents` gets a source**: set by a person, found from links, or
  found by traceroute. Sentinel never changes or removes one a person set.
- **Sentinel must know where it is plugged in itself**; everything is "behind"
  something as seen from there. Found from its own address in the MAC and ARP
  tables, shown on System health, and can be set by hand. Until it is known,
  no parents are filled in.
- A parent is always one step closer to Sentinel, so loops cannot happen and
  a switch with two uplinks gets two parents.
- **This brings "path outages" forward from phase 6** (look-ahead, section 3).

### Signing in to devices (config backup)

- **New crate `sentinel-ssh`.** The first time Sentinel opens a session on a
  device, so the threat model gets its section before the first merge.
- **Only fixed commands, built into the program**, such as `show
  running-config`. Not in profiles, not in settings, not in an import. A test
  lists every command that can be sent.
- **A device's host key is remembered** at the first sign-in. When it changes,
  Sentinel stops, sends no password and says so.
- **Old encryption is off** and can be allowed per device, with a warning on
  the page. Older switches need it, and the SSH library
  ([russh](https://docs.rs/crate/russh/0.66.0)) keeps it behind a switch.
- **A configuration is a secret.** Stored sealed. Passwords, keys and
  communities are blanked out in the page, the diff and the alert. Reading
  the original needs its own permission (`configs.view`), a fresh second step
  and leaves an audit entry.

### Sentinel's own backups

- **The image gets PostgreSQL's own `pg_dump` and `pg_restore`.** So far
  Sentinel starts no other programs; this is the one exception. One module
  may do it, with fixed arguments and no shell, and a lint refuses it
  anywhere else.
- **A restore never touches the running database.** It goes into a new
  database next to it, is checked there, and the two swap names. A failed
  restore changes nothing. This replaces v1's restore in one transaction,
  because [TimescaleDB's steps](https://www.tigerdata.com/docs/self-hosted/latest/backup-and-restore/logical-backup)
  need to run before and after.
- An older backup is brought up to date by the normal migrations. A newer one
  is refused.
- After a restore Sentinel restarts itself, so nothing old stays in memory
  (#28), and starts with alerts held until each check has run once.

### Moving from v1

- **The migrator merges, it does not only add.** By then v2 already watches
  many of the same devices from the phase 3 comparison. A v1 device becomes
  the v2 host with the same serial number or address, and keeps v2's settings.
- **v1 passwords do not come along.** They are stored in an older form
  (bcrypt) than v2 uses. People get an invitation.

## Tasks

Each row is one PR unless it says otherwise. Page tasks include the Help
article, loading, empty and error states, and a browser test. † = check again
after phase 3.

### A. Groundwork

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| A0 | Copy the page designs into `v2/docs/mockups/phase-4/`, names scrubbed; draw the missing ones (see "Page designs"), among them the organization map with 40 and 100 sites; show those to the owner before they are built | none | todo |
| A1 † | Recordings, scrubbed: MAC, ARP, VLAN and neighbor tables of each kind of switch from phase 3, with both ends of a link where possible; v1's `l2` and `sitemap` test cases as a list to port. Checks which devices offer DHCP use, VPN tunnels, QoS and IP SLA over SNMP | none | done (made-up devices; which ones offer DHCP use, VPN tunnels, QoS and IP SLA is checked with F6 to F8) |
| A2 | The map's test bench, **before the layout**: a generator of networks (1, 10 and 100 sites, up to 500 devices), a set of hard ones (ring, two cores, full mesh, ten switches in a chain, 60 switches on one, no firewall, no links, islands, long and non-Latin names, two devices in a homelab), and the checker for promises 1 to 3. The checker must catch faults put in on purpose | none | done (PR #269) |
| A3 | A first layout of rows, lanes and lines through the bench, to prove the approach in "How it keeps them" before more is built on it. Show the owner ten drawings | A2 | done (PR #269) |

### B. What is connected to what

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| B1 † | MAC, ARP and VLAN tables every 5 minutes, kept as "seen from, until" for 30 days: Q-BRIDGE, dot1d, and Cisco per VLAN (community and v3 context). A VLAN that does not answer never empties the others | A1 | done |
| B2 † | Links: one list from neighbors (both ends, one end), bundles, a person's own, and guesses from MAC tables, each with its sources and when it was last seen. Matching rules from v1 (`sitemap/links.go`, short names, "Port N"). Faded after 24 hours unseen, gone after 7 days, but only while both ends can be read (promise 9) | A1 | done |
| B3 | Where each device is: on an access port, behind an access point, behind another switch, or only in an ARP table; maker by MAC address; name from DNS and NetBIOS | B1, B2 | done |
| B4 † | Links between sites: from neighbors, OSPF and BGP, VPN tunnels and the circuits on each site, with speed, use and latency; which path is primary and which is backup (phase 3's redundancy groups), and an alert when the traceroute to a chosen target takes the backup path. Cables, circuits, speed, use, latency and the backup came with C4, standby links with PR #316, VPN tunnels with "Layer" and "Group by" (PR #318), OSPF and BGP with PR #319, and the traceroute alert last | B2 | done (PR #306) |
| B5 | Parents: a source on `host_parents`, where Sentinel itself is, parents from links, then from traceroute for hosts without any (parent scan), with a review list (choice 3). The phase 2 exit test (one core down, one alert) passes with parents nobody typed in | B2 | done |

### C. Map engine (`sentinel-map`)

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| C1 | From links to a drawing plan: bundles, pairs, stacks, groups, rows and lanes. Rules for a network without a firewall, with a loop, or in separate pieces ("Not linked" row) | A3, B2 | done (PR #274) |
| C2 | Slots and lines: tracks, reserved label space, crossing lines kept few and drawn with a gap | C1 | done (PR #274) |
| C3 | Staying put: stored places, spare slots, a removed device's place kept for 7 days, pins, notes and zones as obstacles, "Tidy up" to start over (with undo) | C2 | done (PR #274) |
| C4 | Organization view, both layouts, with a box per site on its main switch | C2, B4 | done (PR #306) |
| C5 | API and live updates: places from the store, states and rates over the live stream, own sites only; a new layout is calculated only when the network changed, away from the main threads and with a time limit; checker and fallback in production | C3 | done (PR #282) |
| C6 | Fast numbers (Should): while someone looks at a map, its links are read every 10 seconds instead of every minute, at most 64 ports per device; stops a minute after the last viewer leaves | C5 | done (PR #301) |

### D. Map pages

| ID | Task | Design | Needs | Status |
| --- | --- | --- | --- | --- |
| D1 | Network map: campus and site view, zoom, Fit, find on map, colors by use, errors or latency, backup paths dashed, details of what you click, map settings. Detail drops away as you zoom out, before it gets too small to read | Network map | C5 | done (PR #285) |
| D2 | Organization view with the "Links between sites" table | Whole organization | C4, D1 | done (PR #306) |
| D3 | Edit layout: move, pin, draw a link (its color can follow a service), note, zone, hide, rename, undo, and the list of changes by hand with who and when. Changes are saved together; two people editing get a warning, not a mix | Production and DR | C3, D1 | done (PR #295) |
| D4 | The map on the site page, "Show on map" on hosts and problems, and the map in TV mode | Site detail | D1 | done (PR #298) |
| D5 | Sites list with a geographic map, and the Maps page listing the automatic maps (choice 6) | Sites, Maps | none | done (PR #303) |

### E. Discovery

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| E1 | Scanner: ranges and exclusions by ping and a few ports, limits, on demand or scheduled, can be stopped, survives a restart; then "what is it" with phase 3's detection, DNS and NetBIOS names and maker | B3 | done |
| E2 | Detection policies: per range or folder, what to look for (SNMP, HTTP and HTTPS, SSH, RDP, SMB, DNS, SMTP, printers) and what to watch; three ready ones | E1 | done |
| E3 | Neighbor crawl over LLDP, CDP and ARP, within the allowed ranges | B2, E1 | done |
| E4 | Inbox: one proposal per device, with site from its subnet, profile and what will be watched; add, add all, ignore with a reason. Something ignored stays ignored | E1 | done |
| E5 | Auto-add rules (Should): by range, maker or name, with a limit per day and a notice of what was added | E4 | done |
| E6 | Add several: paste a list or drop a CSV, review by group, with a dry run; export of hosts as CSV, safe to open in Excel | E4 | done |
| E7 | Pages: Discovery (inbox, scans, ignored, service changes from phase 3) and "Several" and "Scan a subnet" on Add host. Designs: Discovery, Add several | E2 to E6 | done |
| E8 | Certificate sweep (Should): TLS certificates found on scanned addresses, with end date and weak keys, each to be added as a check | E1 | done |

### F. Find a device, tools and paths

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| F1 | Find a device: by name, address, MAC in any form, its last 4 characters, maker or serial; the switch and port, VLAN, path from the core and 30 days of history; a pasted list. Who is signed in and port actions come in phases 7 and 8. Design: Find a device | B3 | done (PR #300) |
| F2 | Wall jacks (Should): import of a patch list (switch, port, room, jack) for people without Rackpath | F1 | done |
| F3 | Network tools: ping and MTR, traceroute, DNS, port check, TLS check, subnet calculator, MAC maker, live output, history of every run. Guard rails from v1: permission, limits, allowed targets, audit log (#20). A run has a "from" field, so phase 5 can add agents. Design: Network tools | none | done (PR #304) |
| F4 | Ping and traceroute from a switch, from a VLAN you choose | F3, G1 | done |
| F5 | Latency graphs: 20 pings a minute to chosen targets and circuits, drawn as a band of best to worst with loss. Kept as five numbers per minute, not 20 | none | done (PR #311) |
| F6 † | VPN tunnels: each site-to-site tunnel up or down, with traffic, as checks on the firewall | A1 | done for FortiGate (PR #311) |
| F7 | Address use: subnets with name and VLAN, used and free, two devices on one address, names in DNS that do not match, DHCP ranges nearly full where the network device tells. Windows DHCP needs the agent (phase 5) | B1, E1 | done |
| F8 † | QoS classes and Cisco IP SLA results (Should) | A1 | done for Cisco |
| F9 | Outside services (Should): "is it them or us" from the vendor's status and Sentinel's own checks; the built-in list; related problems marked "Likely outside". Checks from other sites follow in phase 5. Design: Outside services | F5 | done |
| F10 | NetPath (Should): the route to an outside service with latency and loss per hop, and its history, from the server | F9 | done |

### G. Config backup and rules

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| G1 | `sentinel-ssh`: sign-in by password or key, host keys, fixed commands, limits on time and size, output cleaned of control codes; SSH credentials on phase 3's Credentials page; a fake SSH device for tests | none | done |
| G2 † | Reading the configuration, one PR per vendor: Cisco IOS and IOS-XE, FortiGate, EdgeSwitch, FortiSwitch on its own. What changes by itself (dates, passwords that a FortiGate encrypts anew each time) does not count as a change. UniFi keeps its configuration in the controller: Later | G1 | done |
| G3 | Versions: nightly and on demand, stored sealed, compared, with secrets blanked out; "configuration changed" as a notice; a backup that fails 3 nights is a problem | G2 | done |
| G4 | Rules a configuration must meet ("no telnet", "time servers set"): a line that must or must not be there, by group of devices; the result per device; a starter set | G3 | done |
| G5 | Pages: Configuration tab on the host (versions, compare), and an overview of what is backed up and what breaks a rule. No design yet | G3, G4 | done |

### H. Running Sentinel

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| H1 | Backup: `pg_dump` in the image, nightly, encrypted with a backup key, settings only or with history; how many to keep; first a trial of what each kind contains with TimescaleDB's compressed data | none | done |
| H2 | Restore: into a new database, check, swap, restart; from the page, the command line and an empty install. A test in CI does a real one, history included | H1 | done |
| H3 | Copies elsewhere (SMB share, S3), a weekly trial restore, an alert when a backup fails or is too old. Page: Backups. The runbook "The server is gone" | H2 | done |
| H4 | Active Directory: LDAPS only, several servers, certificate checked, only members of mapped groups, nested groups, sync every 15 minutes, a disabled account locked out within 15 minutes (#79), Domain Admins refused. An empty password is refused before it reaches the server, which would let it in. People are recognized by the directory's own id, never by name or mail address; someone who also uses Sign in with Microsoft stays one person. Sentinel's second step always applies. Page: Authentication | none | todo |
| H5 | What is left of the rules for local accounts: allowed networks, and a notice to the other administrators when one signs in | none | todo |
| H6 | The `sentinel` command: import, export, backup, restore, migrate, reset a user | H2 | todo |
| H7 | Linux packages `.deb` and `.rpm` for x86-64 and ARM: service with its own user, a setup command for PostgreSQL 16 and TimescaleDB or an existing database, upgrades; tested on Debian 12 and 13, Ubuntu 24.04 and 26.04, RHEL 9 and 10 ([supported by TimescaleDB](https://www.tigerdata.com/docs/get-started/timescaledb-supported-platforms)); a signed repository | H6 | todo |
| H8 | Versions: numbered releases next to `edge`, "update available" (can be switched off, sends nothing about the install), "What's new" after an update linked to Help (Should) | H7 | todo |
| H9 | Documentation set per release: guides and API reference made from Help and the API; screenshots in Help taken from the demo by a script (Should) | none | todo |

### I. Moving from v1

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| I1 † | `sentinel migrate-v1`: reads a v1 database or backup, first a dry run with a report (mapped, merged, skipped and why); sites, devices, ports with roles and notes, monitors, servers as pinged hosts, credentials and channels (needs v1's key), closed incidents, MIB files, front panels. Running it twice changes nothing the second time | H6 | todo |
| I2 | Map places, hand-drawn links and hidden links from v1's site maps, and the last 90 days of measured values | I1, C3 | todo |
| I3 | Rehearsal on a copy of the production database: every count compared, a list of differences, how long it takes. Repeated until nothing is unexplained. The copy stays at the owner's site | I2 | todo |
| I4 | The cut-over, step by step with a way back for each step: v1's network and website checks are paused, not deleted; v1 keeps what v2 does not have yet (choice 2); after 14 quiet days the way back ends | I3, J3, J6 | todo |

### J. Finish

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| J1 | Map run: all of A2's networks plus 10,000 random ones, and random changes one after another (add, remove, pin, go down) for promises 4 to 6; the drawn page measured in Chromium and Firefox, both themes, zoom 50 to 200 %; 500 devices calculated in under a second. A smaller set runs on every PR | D3 | done (PR #313) |
| J2 | **Is the map true?** The owner compares each site's map with the real network. Every missing, extra or wrong link is explained and becomes a test, scrubbed | D2 | todo |
| J3 | Phase security review: scans, SSH, stored configurations, map text from devices, AD, backups, the migrator. Every finding is fixed, or written down with the reason | all | 4A part done, see [threat-model.md](../dev/threat-model.md); AD and the migrator with round 4B |
| J4 | Scale: phase 3's 500 devices with neighbor and MAC tables, 20,000 end devices, a /16 scan and nightly config backup at the same time, poll lag under 10 seconds | all of B, E, G | todo |
| J5 | Owner sign-off, once per round; update the "Phases" line in `v2/CLAUDE.md` | J1 to J4, J6 | todo |
| J6 | Security testing before production, on a test install with made-up data (see "Testing security without an outside company") | J3 | todo |

## Order and parallel work

1. **The map first, from both sides:** A2, A3, C1 to C3 need no real devices
   and can start on day one. A1, B1, B2 next to them. H1 to H3 in a third
   thread.
2. **First thing to try: the homelab's own map.** C5, D1, B5. A small network,
   but a real one.
3. **Then the first real test, J2 on one large site**, before D3, D2 and C4
   are finished. If links are wrong it is B2 that needs work, and it is cheap
   to learn that early.
4. **Then in parallel:** one thread takes E, one takes G, one takes F.
5. **Round 4A ends** with J1, J2 and the 4A part of J3 and J4.
6. **Round 4B:** H4 to H9, then I in order. J3 and J6 come before the
   cut-over (I4), with time left to fix what they find.

**Can slip without holding up the cut-over:** C6, E5, E8, F2, F8, F9, F10
and the Should parts of H8 and H9.

## Testing security without an outside company

J6, all with free tools, before v2 goes into production:

1. **Scans of the running app:** a web scanner (OWASP ZAP) signed out and
   signed in as each role, the API tested with wrong and random input made
   from its own description, the image and its packages checked for known
   holes, and the encryption settings of the web address.
2. **A full review of the code that guards something**, all phases together
   and not only what is new: sign-in, sessions, roles and sites, secrets,
   audit log, outgoing requests, and everything read from devices.
3. **Hands-on attempts**, from a written list, each kept as a test where
   possible: get in without the second step, reuse a session or link, see or
   change another site as a limited user, become an administrator, read a
   stored password, reach other systems through checks and tools, attack the
   page through a device's name, trick a scan into giving away a credential,
   restore a harmful backup.
4. **Nothing that can change a device is on.** Until phase 8 there is no such
   feature. From then on each starts switched off, and sign-ins on devices
   stay read-only until the owner turns one on.
5. Sentinel is reachable only from the inside, or through a tunnel that asks
   for a sign-in first.

**What an outside tester would still add:** someone who did not build it. The
same kind of mind writes and reviews this code, so both can miss the same
mistake. An experienced tester also chains small faults into a real break-in,
tests the network around Sentinel and not only the program, and gives a
report others can rely on. J6 lowers the risk; it does not replace that.

## Rows that move

Taken over from [look-ahead.md](look-ahead.md), section 3. The feature list
is changed when the owner agrees with this plan.

| Feature | From | To | Why |
| --- | --- | --- | --- |
| Path outages, automatic parents | 6 | 4 (B5) | Needs only what this phase reads |
| Windows DHCP ranges | 4 | 5 | Needs the agent |
| Network tools, NetPath and Outside services from another site | 4 | 5 | Needs an agent there; from the server in 4 |
| TV mode for any dashboard, public links (map included) | 4 | 8 | Dashboards are phase 8. The map gets its own TV mode here |

The designs also show "Path between", "Export", "changed since" and custom
or weather maps: phase 6. Packet capture and guided troubleshooting on the
Network tools page: phases 8 and 6. Leave them out without leaving holes.

## Tests that carry an issue number

| Issue | What must hold | Task |
| --- | --- | --- |
| #20 | A tool reaches only targets it is allowed to | F3 |
| #28 | After a restore nothing old is left in memory | H2 |
| #79 | An account disabled in AD is locked out within 15 minutes | H4 |

Plus what v1's map got wrong and its notes list: a hidden link came back when
its other end was found; a link drawn twice could not be deleted; old numbers
looked live; an unsaved move stayed on the screen.

## What to check again after phase 3

| Marked † | What testing may change |
| --- | --- |
| A1, B1 | Which tables the real switches answer, how long that takes, and whether 5 minutes is right |
| B2, B4 | How phase 3 stores neighbors, bundles, routes and circuits, and how many links it already gets right. If most switches send no LLDP or CDP, guesses matter more and J2 comes even earlier |
| F6, F8 | Whether the firewalls and routers offer it over SNMP |
| G2 | The order of vendors, and which can be signed in to with read rights only |
| I1 | v2's final shape of ports, profiles and checks, and what the 7-day comparison already moved over |

## Page designs for this phase

A0 copies these from the owner's canvas: Network map (campus, whole
organization, production and DR), Maps, Sites, Site detail, Discovery, Add
several, Find a device, Network tools, Outside services, Backups,
Authentication. The owner said to keep the map designs as they are and to
look at them again during the build: the drawings from A3 are that moment.

One thing in the campus design gives way to the promises above: the slanted
lines from the internet box become right-angle ones. The organization view
keeps its straight lines from the main site. The owner's later rules also win: no explanatory lines on
the page, 50 rows per page, lists in a box of fixed height.

**No design yet**, to be drawn in A0 and shown first: organization map with
40 and 100 sites, Configuration tab and overview, Address use, Latency
graph, parent review list, VPN tunnels on a firewall, "What's new".

| Help article | Covers |
| --- | --- |
| `network-map.md`, `edit-the-map.md`, `map-links.md` | Reading the map, changing it, why a link is there or missing |
| `discovery.md`, `add-several.md`, `parents-found-for-you.md` | Scans, inbox, lists, parents |
| `find-a-device.md`, `network-tools.md`, `latency.md`, `address-use.md`, `vpn-tunnels.md`, `ip-sla-and-qos.md`, `outside-services.md` | One per page |
| `config-backup.md`, `config-rules.md` | A read-only sign-in per vendor, versions, rules |
| `backups.md`, `restore.md`, `active-directory.md`, `install-linux-packages.md`, `command-line.md` | Running Sentinel |
| `moving-from-v1.md` | The move, and the way back |

## Needed from the owner before or during this phase

- A sign-in on switches and firewalls that can only read (G2), and a yes that
  Sentinel may scan the ranges in question (E1).
- A copy of the production v1 database and its key, used at the owner's site
  only (I3).
- A read-only account in Active Directory and groups for Sentinel's roles (H4).
- A place for backup copies (H3), and a signing key for the packages, kept
  in the repo's secrets (H7).
- An hour per site to compare the map with reality (J2).

## The owner's choices

Settled on 2026-12-24: the suggested answer to each.

1. **One test at the end, or two rounds?** Suggested: two. You get the map
   weeks earlier, and moving production is not tested in the same week as
   the map.
2. **What does v1 keep after the cut-over?** v2 gets server agents in phase
   5, and reports, dashboards and status pages in phase 8. Suggested: v1 keeps
   running for exactly those, including its alerts for servers, until v2 has
   them. v2 takes over everything else and pings the servers. The plan says v2
   would accept v1's agents in between; that is work thrown away in phase 5,
   and v1's own reports would lose their data.
3. **Parents: filled in by themselves, or after your OK?** A wrong one can
   keep an alert quiet. Suggested: links seen from both ends are filled in by
   themselves; everything less certain waits in a list with "accept all".
4. **Who may read configurations?** They hold passwords. Suggested:
   administrators only at first; others see versions and changes with the
   secrets blanked out.
5. **An outside penetration test?** Optional: it costs money, and nothing
   waits for it. Suggested: leave it out and do J6 before the cut-over
   instead. It can still be added at any later time; the best moment is
   before phase 8, when Sentinel can first change switch ports.
6. **The geographic map uses OpenStreetMap's servers.** They then see the
   area being looked at and the address of whoever looks, and their
   [rules](https://operations.osmfoundation.org/policies/tiles/) need our page
   to send its own address. Suggested: off until an administrator turns it
   on, with a field for your own map server.

## Notes for later tasks

(Add one line per lesson, newest last.)
