# Phase 3 build plan: network devices (SNMP)

Status: **building** (started 2026-12-24, after the owner tried phase 2 and
approved this plan). It was checked against the finished phase 2 code on the
same day. Source of truth for scope: `v2/docs/plan.md` (phase 3 row) and the
phase 3 rows of `v2/docs/feature-list.md`. What later phases need from this
one is in [look-ahead.md](look-ahead.md).

**What you get:** add a switch, firewall, UPS or printer by its address.
Sentinel signs in over SNMP, works out what it is, offers what it can watch
with the sensible things already checked, and graphs its ports and health.
One down uplink is one alert; a port nobody cares about is none.

**Exit criteria (from the plan):** every v1 device reads the same values in
v2, side by side, for 7 days. Added here, because it is the first phase at
network scale: 500 simulated devices with 25,000 ports run with poll lag
under 10 seconds (met in 90 minutes; there is no 72-hour run, see J1). As in every phase, every page has its Help
article, a security review is done, and the owner signs off.

## How to work this plan

Same rules as phase 1 (`phase-1-core-model.md`, "How to work this plan").
The differences:

- Branches are `p3/<task-id>-<short-name>` and PR titles start `P3-XX:`.
- The owner's auto-merge rule holds for this phase too (asked again and
  confirmed 2026-12-24): merge when CI is green and the PR is clean, then
  start the next task. Post only milestones, blockers and things to test.
- Every merge goes into the `edge` image that test installs run, so each one
  must work and upgrade safely by itself.
- Migrations: phase 3 starts at 0065. The thread that builds the engine hands
  out the numbers; anyone else asks it first. A gap is fine.
- **Real device output never goes into the repo as it was.** It passes the
  scrub tool (A2) first. No work names, addresses, serials or circuit ids in
  commits, fixtures, PRs or screenshots.

Statuses: `todo`, `in progress (PR #n)`, `done`, `dropped (reason)`.

## What phases 1 and 2 already give us

- Hosts, folders, tags, labels, host groups and rules. The setting order
  already has a place for "device profile default"; nothing fills it yet.
- `sentinel_state::Thresholds`: upper and lower levels, percent and rate,
  "for N minutes", recovery levels. No check uses it yet.
- Metrics with 5-minute, hourly and daily summaries, and retention.
- Problems, downtime, host parents, service dependencies, "one outage, one
  alert" (`docs/dev/one-outage-one-alert.md`), actions and escalation.
- A deleted host's outages stay (`problem_hosts`, migration 0036).
- Versions and pending changes. The document of
  [config-versions.md](../dev/config-versions.md) (`sentinel-config`, by name,
  without secrets) is the format for C6. A new kind of configuration needs a
  place in it, and an `Op` if it should be able to wait for a review.
- Own Help articles: a device profile can give a runbook through the
  inherited setting `help.runbook`.
- The phase 0 spikes: `async-snmp` and `mib-rs` read the simulator correctly
  (`v2/spikes/README.md`).
- v1's tested behavior in `backend/internal/{snmp,portmon,portroles,l2,upsmon,custommetric,mib}`.
  Port the test cases along with the logic.

## Decisions for this phase (change them here, in a PR, if wrong)

### Collecting

- **One poll per device, many results.** Today one check is one request. A
  52-port switch must not be asked 52 times, so a *collector* job polls a
  host once and hands back many values and results together. The phase 5
  agent and hypervisors use the same path, so a result names its host: one
  collector may report on several.
- **New crate `sentinel-snmp`.** It wraps `async-snmp` behind our own trait
  and only reads. It has no function that writes to a device, and a test
  keeps it that way. Write access is phase 8, with its own sign-in.
- **When SNMP stops answering, there is one problem.** Every SNMP host gets
  an "SNMP answers" check. Everything read over SNMP depends on it without
  anyone setting that up, goes UNKNOWN and is a symptom.
- **A device that answers with an error is reachable** (v1's Tripp Lite
  lesson). One refused value never loses the rest of the poll.

- **A FortiSwitch is read from the switch itself, also when a FortiGate
  manages it (FortiLink).** Through the FortiGate, Fortinet documents only
  CPU, memory and whether a port is up for each managed switch, and no
  traffic. So a managed switch is a host of its own, with the FortiGate as
  its parent. SNMP is then set on the FortiGate, which passes it to the
  switches, and the FortiGate needs a policy that lets Sentinel reach them;
  the Help article shows both. Where the switch cannot be reached, the
  FortiGate's values are used and the page says that traffic is missing.
  This is from the documentation
  ([managed switches](https://docs.fortinet.com/document/fortiswitch/7.2.4/fortilink-guide/173288),
  [values on the FortiGate](https://docs.fortinet.com/document/fortigate/7.0.0/new-features/265675));
  C4 checks it on real devices first.

### Storing

- **Measured values belong to the device, not to a check.** Checks can be
  added, renamed and removed, and a port's graph must survive that. Values
  read from a device are stored under the reserved service name `@device`,
  with the port or sensor as the instance. A check points at the value it
  judges. Service names starting with `@` are refused from then on.
- **Ports have their own table** with an id that never changes. A port is
  recognized by its name (ifName), then by its MAC address, never by its
  number (ifIndex), which changes after a reboot (#39). The current number
  and past ones are kept, because flows (phase 6) and traps (phase 7) only
  carry the number.
- **A port that is watched is a check named `Interface <ifName>`.** Its
  description is shown next to it but is not part of the name, so editing a
  description on the switch does not start a new check.
- **Two speeds for ports** (choice 4):

  | Ports | Read | Kept as graphs |
  | --- | --- | --- |
  | Uplinks, network links, WAN, server ports, and any port you watch | Every minute | In and out traffic, errors, discards, and unicast, multicast and broadcast packets (12 values) |
  | All other ports | Every 5 minutes | In and out traffic, errors, discards (4 values) |

  At the size in D2, with a guess of 3,000 important ports and 30 health
  values per device, that is about 139,000 series (36,000 + 88,000 +
  15,000). D2 allows about 150,000 for everything, so all counters for all
  ports would not fit. J1 measures it.
- **All data keeps the current value and its 24-hour range**, one row per
  value, not a graph for everything. Choosing Graph or Monitor on a value
  starts its history from then on. Health values of a known device are
  always graphed.

### Judging

- **Thresholds come from rules**, with the device profile's defaults
  underneath. Rules learn to match on the check (its type, its name, and a
  port's role), so "uplinks: warn at 80 %" is one rule and not 200 edits.
- **Alerts for few ports, graphs for all.** By default uplinks, network
  links and WAN ports alert. Server and access-point ports are graphed with
  status alerts off, as in the locked Add device design. Access ports never
  alert.
- **A port shut down on purpose is not a problem.** Down with admin status
  "down" is OK and says so.

### Adding devices

- **Phase 3 adds one device at a time with detection** (choice 2). Pasting a
  list, CSV and scanning a subnet stay in phase 4.
- **Neighbors (LLDP and CDP) and link bundles are read in phase 3** (choice
  3), because finding uplinks by itself depends on them. The map, MAC and
  ARP tables and Find a device stay in phase 4.

### Security

- **A credential is only sent to hosts it is meant for.** Whoever can add a
  host can point it at their own computer and catch the community string.
  So a credential is tied to folders or host groups, and using it elsewhere
  is refused. SNMPv3 with authPriv is the recommended kind; v1 and v2c work,
  marked as unencrypted.
- **Managing credentials is its own permission.** Adding a host needs only
  permission to use the ones for its folder.
- **The audit log records what people do with a credential** (create,
  change, test), not each poll, which would bury everything else. "Last
  worked" and "last failed" are shown on the credential.
- **Everything a device or a MIB file says is untrusted**: size limits on
  answers, walks, tables, text and uploads; no profile can contain a
  command.

## Tasks

Each row is one PR unless it says otherwise. Page tasks include the Help
article, loading, empty and error states, and a browser test.

### A. Groundwork

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| A0 | Copy the page designs from the canvas into `v2/docs/mockups/phase-3/`, names scrubbed; draw the ones that do not exist yet (see "Page designs") and show those to the owner before they are built | none | done |
| A1 | Second SNMP spike, on the current `async-snmp`: agents that refuse a whole GET over one value, engine-ID discovery and time window errors, contexts, a dead device's true timeout, 500 devices at once from one socket pool; then against the owner's homelab gear | none | done; the run on real gear is left |
| A2 | Test devices: the simulator in CI, v1's recordings carried over, and a tool that records a real device and scrubs it (names, addresses, MACs, serials, descriptions, communities) with a check in CI that refuses private data | none | done |
| A3 | LibreNMS device definitions: write down the license finding (see "LibreNMS definitions" below), then a one-time converter from their YAML to our profile format for the vendors we ship | C1 | done, as a tool for the next vendors: ours were written from the makers' documents by then |

### B. Engine

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| B1 | Credentials: SNMP v1, v2c and v3 (SHA-1 and SHA-2, AES-128 to AES-256), sealed, never shown again; kinds for SSH and web sign-ins reserved for phase 4; an ordered list to try, inherited from folder, rule or host; allowed folders and host groups; new permission; Test; last worked and last failed; bulk edit and Clone host carry them | none | done |
| B2 | `sentinel-snmp`: GET, GETBULK walks, one-value-at-a-time fallback, tables, contexts, a deadline per poll (#42), a limit per device, retries set by us, clear errors ("wrong password" against "no answer"); read only | A1, A2 | done |
| B3 | Collectors: a job per device in the scheduler with its own pool and backoff for a dead device; one transaction per device's results instead of one per result; the stale sweep asks the database for quiet checks only; "SNMP answers" check and its automatic dependency; Check now on any SNMP check polls the device | B2 | done |
| B4 | Storage: `interfaces` with their past numbers, `device_values` (All data), `@device` series, `host_inventory` with history; retention or a reason for each (#26); page queries read a check's graph through the value it points at | B3 | done |
| B5 | Threshold rules: a levels value for settings, rules that match on check type, check name and port role, Rule explain for one check, device profile defaults filled in; checks judged with `Thresholds` | B4 | done |
| B6 | Newer threshold kinds: time left ("full in 5 days", on by default for disks and storage) and relative change ("half of what it was", "half of the usual level"), with re-arm | B5 | done |
| B7 | Load test tool: simulated devices (500 with 25,000 ports), so every later task can be measured early, not only in J1 | B3 | done |

### C. What a device is and what it offers

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| C1 | Device profiles: the file format (YAML, versioned), matching on sysObjectID and sysDescr with the most specific winning, building on each other (generic, vendor, model), and what each offers, recommends and sets as thresholds. The same format must later describe an agent's checks (phase 5) | B4 | done |
| C2 | Detected facts: vendor, model, OS and version, serial, name, location, contact, uptime; a suggested name from reverse DNS (NetBIOS names and vendors looked up by MAC address come with the phase 4 scan); automatic labels (`vendor:`, `os:`, `model:`), the Role tag when sure and Needs a look when not; new host kinds (network device, UPS, printer) | C1 | done |
| C3 | Service discovery: what a device offers now against what is watched; new, gone and changed, every 4 hours; accept, or ignore with a reason; a "services changed" notice; a problem whose sensor is gone closes (#40) | C1 | done |
| C4 | Shipped profiles for switches, routers and firewalls: generic; Cisco IOS and IOS-XE (Catalyst 2960, 3850, 4500 and 9300 families, stacks and chassis) and NX-OS; Ubiquiti EdgeSwitch (24 and 48 port, 16 XG) and UniFi switches; FortiGate, from small desktop models to rack models, alone and as a pair; FortiSwitch, on its own and managed by a FortiGate (see Collecting); HP and Aruba. Access points (UniFi) get up or down, uptime and traffic; Wi-Fi clients and channels stay Later. Numeric OIDs for Cisco: its MIB files cannot be shipped. One PR per vendor | C1, E1 | done, not yet tried on real devices |
| C5 | Hardware inventory: chassis, modules, power supplies, fans and SFPs with part and serial numbers; every change kept with its date ("firmware 17.6.4 to 17.9.3 on Nov 2") | C2 | done |
| C6 | Import and export as files: profiles, folders, rules and actions, in the format phase 2's snapshots use (F2); every import shows a preview with the safety check, which hosts it would match and what it would collect; never contains secrets | C1 | done |

### D. Ports

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| D1 | Port values: traffic, packets, errors, discards, utilization, status, speed, duplex, VLANs, description; 64-bit counters, with wraps and restarts told apart (#41) so no graph ever shows a false spike | B4 | done |
| D2 | Port identity through renumbering, stack changes and replaced modules (#39), with recordings of each | D1 | done |
| D3 | Neighbors (LLDP and CDP) and link bundles, matched to Sentinel's own hosts, with when each was last seen. Stored so that phase 4's map draws from it | D1 | done |
| D4 | Port roles: uplink, network link, WAN, server, access point, phone, access, unused; found from neighbors, bundles and default routes, with the reason shown; one a person set never changes by itself (v1 `portroles`) | D3 | done |
| D5 | Port checks: status, utilization, errors and discards per second, speed or duplex change, flapping (v1's tracker); which ports are watched, by role and rule; "shut down on purpose" is OK | D4, B5 | done |
| D6 | 95th percentile and totals per port and per group of ports, by month, from the 5-minute averages, in the site's time zone | D1 | done |
| D7 | Optics (light levels and temperature, with the module's own limits) and, as a Should, PoE per port and per switch | D1 | done |

### E. Health, power and printers

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| E1 | CPU, memory, temperature, fans, power supplies, storage, stack members and modules, from the standard tables and the vendor's own where those are missing | C1 | done |
| E2 | Restart detection that survives a restart of Sentinel and a missed poll (#44), and tells a restart from the uptime counter wrapping after 497 days | B4 | done |
| E3 | UPS and power: battery, minutes left, load, voltages, on battery, self-test, outlet load; profiles for APC, Eaton and Tripp Lite; v1's `upsmon` rules and tests | E1 | done, but outlet load; Eaton and APC wait for a real one |
| E4 | Printers (Should): toner and drum, page count, jam and door, from the standard printer tables so that any brand works; tested with Brother, HP and Kyocera | E1 | done, but tried with made-up printers only |

### F. Redundancy

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| F1 | Internet providers and circuits on a site (name, speed, account, the port it is on, primary or backup). A phase 1 row that was not built; F2 needs it | D4 | done |
| F2 | Redundancy groups and "Site unreachable": one link down is a warning, all of a site's links down is one problem for the site (choice 5) | F1 | done |
| F3 | Running on backup: default route and next hop, BGP and OSPF neighbors, HSRP and VRRP, bundle members, firewall pair role and sync. Traffic on a backup path opens "Running on backup path: redundancy lost" and clears when it is back. Two PRs: routes and neighbors, then pairs. Traceroute paths follow in phase 4 | F2 | done |

### G. Your own SNMP checks

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| G1 | MIB library: add files or a zip, with size and count limits, needed files named when missing, and bad lines pointed at; parsed off the main threads with a time limit; shipped IETF files | B2 | done |
| G2 | Custom SNMP checks: pick a model or device, walk it, list what answers with recommended values first, choose what to watch, "Try on one device first", save into a custom profile. A MIB's traps are listed; choosing what they do waits for phase 7 | G1, C1 | done |
| G3 | A single value as a check: OID, text or number, limits, from the host's page. The Nagios import then brings `check_snmp` checks over, which it lists as "Later" today (`nagios/checks.rs`) | B5 | done |
| G4 | SNMP get and walk as a tool, only on hosts in Sentinel, decoded with the MIB library, with limits and the audit log | G1 | done |
| G5 | Values from a web API (Should): a number from JSON or by pattern on a website check, with limits and a graph | B5 | done |

### H. Pages

| ID | Task | Design | Needs | Status |
| --- | --- | --- | --- | --- |
| H1 | Credentials | Credentials | B1 | done |
| H2 | Add host, "A network device": address, detect, choose what to watch with the recommended items checked, where and tags, save; the same for a UPS and a printer. A host that is only pinged today can be given SNMP later, from its page, and keeps its history | Add device | C2, E1 for a first version with the generic profile; C4, D5 to finish | first version done; ports to choose from come with D5 |
| H3 | Host page for a device: tiles, what's monitored, uplink traffic, neighbors, front panel, quick actions (SNMP test); only what this kind of host has | Host detail | H2, E1 | done (uplinks are on top of the Interfaces tab) |
| H4 | Interfaces tab and the port page: traffic, errors, 95th percentile, neighbor, VLANs, optic, identity, thresholds and where they come from | Interface detail; the tab is to be drawn | D5, D6 | done |
| H5 | Front panels, realistic and simple, with live port state and the layout editor (v1's drawings and model table) | Host detail, v1 | H4 | done |
| H6 | All data tab with Monitor and Graph per value, and service changes to accept or ignore | Host: All data | C3 | done |
| H7 | Inventory and Neighbors tabs, inventory changes in the host's history | [Neighbors](../mockups/phase-3/neighbors.png), [Inventory](../mockups/phase-3/inventory.png) | C5, D3 | done (changes are on the Inventory tab, not in History) |
| H8 | Graphs: the Graphs tab with a default layout from the profile; zoom by dragging, compare with the period before, problems and downtime as bands, export PNG and CSV; graph builder for any values across hosts, saved | Graph builder to be drawn | D1 | done (the layout comes from what is measured, not from the profile) |
| H9 | Device profiles (advanced): list, test on a host, clone, edit (Should), import with preview, export | Device profiles | C6 | done |
| H10 | Custom SNMP checks, and the full tree under Advanced with the SNMP tool | Custom SNMP checks, Browse tree | G2, G4 | done |
| H11 | Sites: circuits, redundancy groups and "on backup" on the site; problem detail for a failover | Site detail, Firewall failover | F3 | done |
| H12 | On-call page, with rotations off: groups, day and night, claim and escalate, who's on what, "Who watches Sentinel?" (phase 2 built the outside heartbeat; the rest of the engine is I5) | On-call | I5 | done |

### I. Smaller features

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| I1 | Keep outage history when a host is deleted (choice 6). Must come before I2 | none | dropped (moved to phase 2 by the owner) |
| I2 | Retired hosts (Should): down for 30 days moves a host to "Retired?", and a person confirms removal. Hosts in downtime, paused, or behind something that is down do not count | phase 2's kept outage history | done |
| I3 | Custom fields (Should): asset tag, owner, purchase date, warranty end, with a reminder check before warranty or support ends | none | done |
| I5 | On-call engine: groups, day and night, rotations, claim and escalate, and an action step "whoever is on call". Found missing in the check of 2026-12-24: phase 2 left on-call optional and built none of it | none | done (not built: swap requests, a message when a turn begins, a calendar feed) |
| I4 | The page you land on after signing in, per person or role (Should) | none | done |

### J. Finish

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| J1 | Scale run: 500 simulated devices and 25,000 ports: lag under 10 seconds, memory level, database growth against the plan's estimate, and a dead site of 50 devices that does not slow the rest | all of B, D, E | done (90 minutes: 0.9 s late at worst, memory level). The 72-hour run was dropped (owner, 2026-12-30); a [three-day watch](../dev/load-test.md#still-to-do-the-three-day-watch) during the first production rollout takes its place and does not hold up this phase |
| J2 | Side by side with v1: a script reads v1's values with a read-only database user, compares them with v2's for 7 days and lists every difference; each is fixed, or explained | all of C to E | dropped (owner, 2026-12-28: Sentinel 1 is gone, nothing moves from it) |
| J3 | Phase security review: threat model for SNMP, credentials, MIB uploads and imports; fuzz tests for answers and files; `cargo audit`, `cargo deny`, `npm audit` | all | done |
| J4 | Owner sign-off: walk through every phase 3 page with real devices; update the "Phases" line in `v2/CLAUDE.md` | J1 to J3 | todo |

## Order and parallel work

1. **Groundwork and engine first:** A1, A2, B1 to B4, B7. Everything rests
   on them, so one thread builds them alone. A0 can run next to it.
2. **First thing to try: one switch.** C1, C2, D1, D2, E1, E2, H1, a first
   H2 and H3 with the generic profile. The owner can add a real switch in the
   homelab and look at it.
3. **Then alerts that make sense:** B5, D3 to D5, C3, C4, H4, H6. Now
   uplinks alert and access ports stay quiet.
4. **Then in parallel:** one thread takes E3, F and G, the other takes the
   remaining pages (H5, H7 to H12), with I5 before H12.
5. **Shoulds** (B6 is a Must; E4, G5, I2 to I4, PoE and the profile editor
   are not) fill gaps and can slip without holding up J.

J1 and J2 no longer need days of waiting: the 72-hour run and the comparison
with v1 were both dropped by the owner.

## Issues that become named tests

| Issue | What must hold | Task |
| --- | --- | --- |
| #39 | A reboot that renumbers ports keeps each port's history, settings and alerts | D2 |
| #40 | A problem on a sensor or port that is gone closes, with a note | C3 |
| #41 | A counter reset is not mistaken for a wrap: no spike in the graph | D1 |
| #42 | A slow or half-dead device cannot hold up the others | B2, B3 |
| #44 | A restart is detected after a failed read or a Sentinel restart, and does not cause false port flaps | E2 |

Plus every quirk v1 handles, each with its recording: Tripp Lite's refused
GET, Cisco's per-VLAN contexts, radios without the 64-bit table, EdgeSwitch
model names that do not say the model, UniFi port numbering.

## Page designs for this phase

The locked designs, with sample names, are renders in `v2/docs/mockups/phase-3/`:

| Page | Render | Task |
| --- | --- | --- |
| Add host, "A network device" | [add-device.png](../mockups/phase-3/add-device.png) | H2 |
| Host page | [host-detail.png](../mockups/phase-3/host-detail.png) | H3, H5 |
| Port page | [interface-detail.png](../mockups/phase-3/interface-detail.png) | H4 |
| All data | [host-all-data.png](../mockups/phase-3/host-all-data.png) | H6 |
| Credentials | [credentials.png](../mockups/phase-3/credentials.png) | H1 |
| Device profiles | [device-profiles.png](../mockups/phase-3/device-profiles.png) | H9 |
| Custom SNMP checks, and the full tree | [custom-snmp.png](../mockups/phase-3/custom-snmp.png), [snmp-tree.png](../mockups/phase-3/snmp-tree.png) | H10 |
| Site | [site-detail.png](../mockups/phase-3/site-detail.png) | H11 |
| Interfaces tab | [interfaces.png](../mockups/phase-3/interfaces.png) | H4 |
| Inventory tab | [inventory.png](../mockups/phase-3/inventory.png) | H7 |
| Neighbors tab | [neighbors.png](../mockups/phase-3/neighbors.png) | H7 |
| Graphs | [graph-builder.png](../mockups/phase-3/graph-builder.png) | H8 |
| Site with circuits and redundancy groups | [site.png](../mockups/phase-3/site.png), [site-redundancy-group.png](../mockups/phase-3/site-redundancy-group.png) | H11 |
| Retired hosts | [retired-hosts.png](../mockups/phase-3/retired-hosts.png) | I2 |
| Custom fields | [custom-fields.png](../mockups/phase-3/custom-fields.png), [custom-fields-edit.png](../mockups/phase-3/custom-fields-edit.png) | I3 |
| Firewall failover | [problem-ha-failover.png](../mockups/phase-2/problem-ha-failover.png) (phase 2) | H11 |
| On-call | [on-call.png](../mockups/phase-2/on-call.png) (phase 2) | H12 |

As before, they show things from later phases (flows, events, config backup,
firmware advisories, map): leave those out without leaving holes. Explanatory
lines in a design are notes for the builder, not text for the page. The menu
and the frame are as the app has them now, not as drawn.

The owner's changes since those designs win over them: Add host starts with
"What do you want to monitor?", a page shows only what fits the kind of host,
and long lists are 50 rows per page in a box of fixed height.

The owner approved the drawings of A0 on 2026-12-24. Graphs and Sites are
new items under Visualize; Retired hosts opens from a line on the Hosts page;
Custom fields is a tab of Tags and labels. `site.png` replaces
`site-detail.png` where they differ.

| Help article | Covers |
| --- | --- |
| `add-a-network-device.md` | Turning on SNMP on the device (per vendor, with FortiSwitch behind a FortiGate), adding it, what gets watched |
| `snmp-credentials.md` | Which kind to use, who can use it, Test |
| `ports.md`, `port-roles.md`, `front-panels.md` | Ports, uplinks, thresholds, 95th percentile |
| `device-health.md`, `ups.md`, `printers.md` | Health values and what the alerts mean |
| `all-data.md`, `service-changes.md`, `inventory.md`, `graphs.md` | The host page's tabs |
| `redundancy.md` | Circuits, groups, "running on backup" |
| `device-profiles.md`, `custom-snmp-checks.md`, `snmp-tool.md`, `import-export.md` | The advanced pages |
| `on-call.md`, `retired-hosts.md`, `custom-fields.md` | The smaller features |

## LibreNMS definitions

The owner agreed to use them after a license check (2026-12-10). The check:
LibreNMS's licensing page has new files say "GPL version 3, or (at your
option) any later version", and says bundled MIB files are not covered by its
license. Sentinel is AGPL version 3 only. Section 13 of both licenses allows
combining GPLv3 and AGPLv3 code. So their definitions may be used, with
attribution kept and the files marked as theirs. **Their copies of vendor MIB
files are not to be taken**; each belongs to its vendor. A3 checks the headers
of the files it converts. This is a reading of the licenses, not legal advice.

## The owner's choices

Work follows the suggested answer unless the owner says otherwise.

1. **Where to test?** Suggested: homelab first. Then a second Sentinel 2 at
   work that only reads, next to v1, for the 7-day comparison. The work
   devices must allow SNMP from its address.
2. **Adding a device with detection.** The feature list has "Add device"
   in phase 4, but phase 3 is of little use without it. Suggested: one
   device at a time now; paste a list, CSV and scan in phase 4.
3. **Neighbors in phase 3.** Suggested: yes, read them now, because that is
   how Sentinel finds uplinks. The map stays in phase 4.
4. **How often to read ports.** Suggested: uplinks, servers and watched
   ports every minute, other ports every 5 minutes.
5. **"Site unreachable."** The feature list has it in phase 8, but
   redundancy groups (phase 3) build on it. Suggested: phase 3.
6. **Outage history of a deleted host.** Decided 2026-12-23: keep it under
   the host's old name, built in phase 2.
7. **Which vendors come first.** Settled; the order is not written here.

## Notes for later tasks

(Add one line per lesson, newest last.)

- **Check against phase 2 (2026-12-24):** `services.kind` also has `self`
  (Sentinel's own parts), so a new CHECK starts from migration 0027's list.
  `hosts.kind` came with migration 0028. The stale sweep still reads every
  check's status, as B3 assumes. `Layers::profile` in `folders/resolve.rs`
  waits for C1. The permission `devices.configure` says "from phase 3" in the
  app; writing to devices is phase 8, so B1 corrects the text.
- **A1 (2026-12-24):** results in `spikes/README.md`. SNMPv3 can tell a wrong
  user or password from no answer; a wrong community or privacy password
  cannot be told apart from it. One socket is enough for 500 devices.
- **A2 (2026-12-24):** simulated devices are `sentinel-simdevice`, plain Rust
  in the test itself, so CI needs no container. A text column stays in a
  recording only when it is listed (`scrub.rs`); give a vendor's own columns
  with `--keep` after looking at them.
- **B1 (2026-12-24):** what a host tries is `Places::usable`
  (`credentials.rs`), never the setting by itself: places are checked again at
  each use, because hosts move. "Last worked" and "last failed" have columns
  (migration 0065); B2 and B3 fill them. MD5 and DES are not offered.
- **B2 (2026-12-24):** `sentinel-snmp` ([notes](../dev/snmp.md)) is the only
  crate that uses the SNMP library. `Snmp` is in `AppState`. B3 takes
  `credentials::login` and `Places::usable`, keeps the `Login`s, and calls
  `store::worked` and `store::failed`. A walk with `complete: false` must not
  make a port or sensor look gone (D1, C3).
- **B3 (2026-12-24):** checks read from a device are services of the kind
  `snmp` with a `part`; [devices.md](../dev/devices.md) says how to add one.
  Whoever adds the first other part (D5, E1) also makes "SNMP answers" when
  the host has none, and refuses to delete it while others need it.
- **B4 (2026-12-24):** migration 0067; [devices.md](../dev/devices.md#what-is-kept).
  D1 calls `ports::sync` in a transaction and uses the ids as instances. Pass
  `complete: false` after a walk that was cut short. Clone host must leave out
  checks with `params.instance`, or find the same port on the copy (D5).
- **B7 (2026-12-24):** `sentinel-loadtest devices` and `seed-devices`
  ([load-test.md](../dev/load-test.md#simulated-switches-phase-3-b7)). D1, D5
  and E1: add your checks to `seed-devices` and note the numbers there.
- **C1 (2026-12-24):** `sentinel-profiles`, format in
  [device-profiles.md](../dev/device-profiles.md). Only `generic` ships; C4 and
  E3 add files to `SHIPPED` in `library.rs`. E1 reads what `snmp` describes. The
  file's `Limits` become the state engine's `Thresholds` (B5).
- **C2 (2026-12-24):** [devices.md](../dev/devices.md#what-a-device-is).
  Host kinds `network`, `ups` and `printer` (migration 0068) are in the app's
  list; H2 gives them their form in Add host with `POST /devices/detect`. What a
  device offers is not in that answer yet: E1 adds it.
- **D1 (2026-12-24):** [devices.md](../dev/devices.md#ports), migration 0069.
  Ports that matter are only those with a check and bundles so far: D4 adds the
  roles in `Ports::often`. They keep 14 graphs, not 12: errors and discards of
  both directions together are kept for every port, so that a port's history goes
  on when it starts to matter. D5 makes `check_params` accept `part: port` and
  judges the readings in `judge`. The pages have `GET /hosts/{id}/ports`, a
  port's graph and `/values`.
- **D2 (2026-12-24):** `ports_keep_their_history_through_changes`
  (`tests/devices.rs`) plays a renumbering restart, a stack member that joins
  without one, a replaced switch and one that leaves, on a recording. A port is a
  place: the same name on a new switch keeps the history and settings.
- **E1 (2026-12-24):** [devices.md](../dev/devices.md#health). Vendors' own
  tables are profile data and come with C4 and E3; stack members and modules say
  how they are when the device has ENTITY-STATE-MIB, and C5 lists them. B5
  replaces `Sample::limits` with the levels of rules and keeps what
  `Shared::levels` remembers with the check. `offers` in `/devices/detect` has no
  ports yet: D5 adds those worth watching.
- **E2 (2026-12-24):** [devices.md](../dev/devices.md#restarts), migration 0070.
  D5 can tell with `snmp_devices::uptime` that ports went down with the device.
- **C4, begun (2026-12-24):** UniFi consoles, gateways, switches and access
  points have profiles for what they are, from how version 1 saw them. Their
  health comes from the standard tables until a real one was read.
- **B5 (2026-12-24):** [rules.md](../dev/rules.md#levels-levels), migration 0071.
  Rules match on a check's name and kind; by port role with D4, which adds the
  column. D5 adds `levels.` settings for ports and F3 for UPSes, each with a line
  in `INHERITED`. Levels have no recovery level yet: B6. The levels of ping,
  website and other checks stay on the check itself.
- **D3, D4 (2026-12-24):** [devices.md](../dev/devices.md#neighbors), migration
  0072. H7 has `GET /hosts/{id}/neighbors`; ports have a role, its reason and
  their bundle, and `PUT /hosts/{id}/ports/{port}/role`. A role for a port comes
  from what its neighbor says, so a rule for `uplink` ports finds the right ones
  by itself (D5 adds the condition). Phase 4: both ends of a link are two rows of
  `neighbors`, one for each host; `peer_port_id` is the other end. Finding the way
  up by the MAC address of the gateway needs the address tables (phase 4).
- **D5 (2026-12-24):** [devices.md](../dev/devices.md#port-checks), migration 0073.
  One check per port that says it all, instead of one for each value. Uplinks,
  network links and WAN ports get theirs by themselves (`ports.watch`), so the pages
  need no list of ports to choose from when a device is added; a port in the API has
  its `service_id`. To watch one more: `POST /hosts/{id}/services` with `part: port`
  and the port's id. C3 closes what is left of a port that is gone. H4 shows
  `usual_speed_bps` and the levels (rule explain works for a port's check).
- **E3 (2026-12-25):** [device-profiles.md](../dev/device-profiles.md#upses). All data
  in profiles, no code of its own: `built_in: ups` is gone from the format. A match
  can ask for a value (`answers`), which F3 and E4 can use too (printers are known
  by the printer MIB). F3's `levels.` settings for UPSes are in with this.
- **C3 (2026-12-25):** [devices.md](../dev/devices.md#offered-and-watched), migration
  0074. Not every 4 hours but after three polls that agree. The "services changed"
  notice is "SNMP answers" as a WARNING for what is gone; what is new raises nothing.
  For H6: `GET` and `POST /hosts/{id}/offers` (`status`: watched, new, ignored, gone,
  available; join with `/values` by metric and instance), `gone` there for checks to
  delete, and `GET /devices/changes` for a count per host.
- **C4, Ubiquiti switches (2026-12-25):**
  [device-profiles.md](../dev/device-profiles.md#switches). EdgeSwitch and UniFi
  switches say CPU, memory, temperature, fans, power supplies and PoE. To be checked
  against a real one. PoE of a single port came with D7.
- **C4, Fortinet (2026-12-25):** [device-profiles.md](../dev/device-profiles.md#fortinet).
  FortiGate alone and as a pair, and FortiSwitch (always asked itself). To be
  checked against real ones, first the numbers of `fgHaSystemMode` and
  `fgHaStatsSyncStatus`. A failover shows as another serial number in the
  history of the host; an alert for it is not made yet. A `worst` check speaks for
  a whole table.
- **C4, Cisco (2026-12-25):** [device-profiles.md](../dev/device-profiles.md#cisco).
  IOS, IOS XE and NX-OS, with stacks. Tested with made-up devices only. Not read
  yet: the redundancy of two supervisors (CISCO-RF-MIB) and StackPower.
- **C4, HP and Aruba (2026-12-25):**
  [device-profiles.md](../dev/device-profiles.md#hp-and-aruba). ArubaOS-Switch and
  AOS-CX; Comware gets `generic`. The pair of two AOS-CX switches (VSX) is not read
  yet. With this C4 is built; what is left is reading real devices, best with the
  scrub tool (A2), so that a recording can become a test.
- **First real devices (2026-12-25):** a UniFi Pro switch with PoE and a Tripp Lite
  UPS with a PowerAlert card were compared with their profiles. The switch
  gives CPU, memory, eight temperatures, both fans and the power supply as written.
  It has neither the standard PoE table (105.1.3) nor Broadcom's (4413.1.1.15.1): its
  PoE is only in the UniFi controller. The UPS card leaves the battery temperature
  and the self-test out of the UPS-MIB, so both now come from Tripp Lite's tables,
  with the serial number. Its battery dates are those of the day the card was set up
  until someone enters the real ones, so nothing is built on them.
- **C5 (2026-12-25):** [devices.md](../dev/devices.md#what-a-device-is). For H7:
  `GET /hosts/{id}/inventory` (`parts` with `kind`, those that are gone have
  `gone_at`; `changes`, where an empty `field` means that the part came or went).
- **UniFi gateway (2026-12-25):** a Dream Machine SE with UniFi OS 6 was compared too.
  CPU, memory, load, temperatures and fan speeds come from Net-SNMP's own tables; it has
  neither HOST-RESOURCES-MIB nor ENTITY-SENSOR-MIB
  ([device-profiles.md](../dev/device-profiles.md#unifi-consoles-and-gateways)).
- **Port names (2026-12-25):** checks of ports carry the port's description, "Interface
  0/26 (Kitchen camera)", and are renamed when that changes, migration 0079
  ([devices.md](../dev/devices.md#port-checks)).
- **C6, first part (2026-12-25):** people's own profiles,
  [device-profiles.md](../dev/device-profiles.md#peoples-own), migration 0075. For
  H9: `GET /device-profiles` and `/{id}` (`checks`, `source` for export and Clone),
  `POST /preview`, `POST /test`, `PUT` and `DELETE /{id}`. "Import as hidden" is
  `hidden: true`. G2 saves its custom profiles the same way.
- **F1 (2026-12-25):** [redundancy.md](../dev/redundancy.md#circuits), migration 0076.
  For H11: `GET` and `POST /folders/{id}/circuits`, `PUT` and `DELETE /circuits/{id}`.
  There is no list of providers: the name is a text field that can offer those already
  used.
- **F2 (2026-12-25):** [redundancy.md](../dev/redundancy.md#redundancy-groups),
  migration 0077. For H11: `GET` and `POST /folders/{id}/redundancy`, `PUT` and
  `DELETE /redundancy/{id}`. The problem is on the group's check (service kind
  `group`); its page can show the group. F3 adds what a device says about its own
  redundancy.
- **F3 (2026-12-25):** in one PR, as routes and pairs share all of their code;
  migration 0078 ([redundancy.md](../dev/redundancy.md#what-a-device-says-itself)). For
  H11: a check that is not as usual has `usual` in its `params`; a button "This is how it
  should be" saves the check without it. Written from the MIB files, not tried on a real
  router or pair.
- **G1 (2026-12-25):** migration 0120, `/api/v2/mibs` ([mibs.md](../dev/mibs.md)). For
  H10: an upload answers per file, with `missing` (name these: the person has to find
  them) and `problems` by line. J3: the fuzz tests can start from
  `files_made_to_break_the_reader`.
- **G4 (2026-12-25):** `POST /hosts/{id}/tools/snmp`; `reach` and `show` there are for G2 too.
  No migration.
- **G2 (2026-12-25):** `/api/v2/snmp-checks` makes a device profile file out of what
  someone chose ([mibs.md](../dev/mibs.md#checks-out-of-a-mib)); no migration. For H10: a
  model has no list of its own yet; pick a host, then show
  `/device-profiles/preview` ("8 devices get this") before saving. Traps of a MIB are in
  `/mibs/modules/{name}`.
- **C6, second part (2026-12-25):** export and import of folders, rules, actions and
  what they refer to, with buttons under Admin > Earlier versions
  ([config-versions.md](../dev/config-versions.md#files)); no migration. Settings that
  refer to things by id need a line in `names.rs`, or a file cannot carry them.
- **G3 (2026-12-25):** `devices/single.rs`; `part: "value"`
  ([devices.md](../dev/devices.md#single-values)). On the web it is `SNMP_VALUE` in
  `service/kinds.ts`, offered only when adding a service to a host. Only `check_snmp`
  comes over from Nagios; no migration.
- **B6 (2026-12-25):** [rules.md](../dev/rules.md#levels-levels), `devices/trend.rs`; no
  migration. For the agent's disks (phase 5) the same `Past` works on any series:
  `Graph` says which. A single value (G3) has fixed limits only.
- **G5 (2026-12-25):** `value_*` settings of a website check, kept as the metric `value`;
  a number at `json_path` is a graph without any limits too. No migration.
- **LibreNMS (A3):** the converter makes drafts and none of their files is in the
  repository. Their row names are MIB names, so a draft needs the MIB, or a person,
  for its `label`.
- **Security review (J3):** results in `docs/dev/threat-model.md`. New readers of
  devices or files go into a "nonsense" test (`sentinel_simdevice::nonsense`).
- **Side by side with v1 (J2):** dropped with Sentinel 1 (owner, 2026-12-28); the tool `compare-v1` is gone.
- **Scale run (J1):** results in [load-test.md](../dev/load-test.md). `cause_of` and what it
  calls are PL/pgSQL now, for its kept plans (0121). Rates of ports are rounded before they
  are kept; do the same for other values that come out of a division. Migrations up to 0122.
- **From the owner's test (2026-12-25):** links to a gateway or switch that says too little
  of itself have alerts too, by the Role of our own host (`known_as`). Linux servers and NAS
  devices count as servers and stay off the map (`heard_as_servers`).
