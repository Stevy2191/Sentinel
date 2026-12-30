# Look ahead: phases 4 to 9

Written 2026-12-23, while phase 2 was being built. Question: does anything
in phases 4 to 9 need something from phase 2 or 3, so the foundation does not
have to be redone? This is not a plan for those phases: each gets its own,
one phase ahead. Read this before writing or changing a phase plan, and take
a row out once it is settled.

**Result:** the foundation holds. The database, checks, problems and "one
outage, one alert" fit what comes later. Three things need care now, two
later designs would not work as written, and some rows in the feature list
are in a phase before something they need.

## 1. Settle in phase 2 or 3

| What | Why it matters later | Where |
| --- | --- | --- |
| **Deleting a host deletes its outages.** `problems` goes with the host, and so do its timeline and who was told | The incident report (5), reports and SLA (8) are for leadership. An outage must not vanish because the switch was replaced. History lost before the fix cannot be brought back | Decided by the owner 2026-12-23: keep them, built in phase 2 |
| **Who was told, and when**, must be readable without the host, user or action that it was about, and a message need not be about a problem | Incident report (5); scheduled reports (8) are sent the same way | P2-D1 |
| **Conditions and operations of actions** need room for new kinds | Port role (3), run on an agent (5), traffic (6), event source (7), business service (8) | P2-D4, D5 |
| **One format for snapshots, import, export and migration**, by name and not by database id, without secrets | Config as code (3), v1 migration and backups (4) | P2-F2, P3-C6 |
| **Pending changes** keep who proposed apart from who approved | An AI assistant's change is a proposal a person approves (6) | P2-F3 |
| **Results of quick actions** go in the problem's timeline | The incident report's timeline shows them (5) | P2-E2 |
| **One poll, many results, on several hosts** | The agent (5) and Nutanix or Proxmox (5) report for many checks and many hosts at once | P3-B3 |
| **A port's id never changes, and its past numbers are kept** | Flows (6) and traps (7) name a port by its number at that time; map links (4), front panels and Rackpath (7) point at the port | P3-B4, D2 |
| **Neighbors keep both ends and when they were last seen** | The network map (4) draws from them, with stable positions; change detection (6) | P3-D3 |
| **Profiles, inventory and thresholds are not tied to SNMP** | The agent's checks (5) use the same ones, and firmware watch (9) reads the inventory | P3-C1, C5, B5 |
| **Host parents say who set them** (a person or Sentinel) | Parent scan (4) and topology (6) fill them in and must never replace one set by hand, as with tags | First task of phase 4 that fills them; an added column |

The phase 2 items above were passed to that work on 2026-12-23. They change
how things are stored, not what phase 2 delivers.

## 2. Later designs that need a different approach

### Agents behind a reverse proxy (phase 5)

The plan has each agent prove itself with its own certificate (mutual TLS).
The install guide puts Sentinel behind a reverse proxy, and a proxy ends the
encrypted connection: Sentinel never sees the agent's certificate in the
handshake. Cloudflare, for example, can only pass it on as a header.

**Suggested:** each agent has its own key and signs what it sends. That works
directly and through any proxy, and revoking still takes effect at once. A
separate port for agents with real mutual TLS can be an option. The owner
agreed to signed reports on 2026-12-24. Nothing in phases 2 and 3 depends on it.

### Traffic, traps and syslog in Docker (phases 6 and 7)

These arrive as UDP and are matched to a host by the sender's address. A web
proxy or Cloudflare Tunnel set up for the web page does not carry them, and
some Docker network setups replace the sender's address with Docker's own.
**Suggested:** the first task of phase 6 tests this with the Compose file, and
the install guide says which setup to use. System health should warn when
everything seems to come from one address.

## 3. Rows that are in a phase too early

Each needs something from a later phase. Suggestions only: the feature list
is unchanged until the owner agrees, phase by phase, when that plan is
written.

| Feature | Listed in | Needs | Suggested |
| --- | --- | --- | --- |
| Site unreachable | 8 | It is needed **by** redundancy groups (3) | 3 (choice 5 in the phase 3 plan) |
| Path outages, automatic parents | 6 | Only the topology of 4 | 4, with parent scan |
| DHCP scopes from Windows (IP address management) | 4 | The agent (5) | Subnets, conflicts and DNS in 4; Windows DHCP in 5 |
| NetPath and Outside services "from each site" | 4 | Something at each site that can check: the agent (5) | From the server in 4; from the sites in 5 |
| Network tools from an agent | 4 | The agent (5) | From the server in 4, the agent in 5 |
| Status page editor | 5 | Business services (8) | 8 |
| Outage heatmap, share link for a dashboard | 5 | Dashboards (8). People's own Overview pages were moved up and built in December 2026 (`docs/dev/overview-pages.md`); they are what dashboards can grow from | 8; the link for a problem can stay in 5 |
| Business services and SLA in the incident report | 5 | Business services and SLA (8) | The report in 5 without those two lines; added in 8 |
| Alert when a trap arrives, chosen in Custom SNMP checks | 3 | Trap receiver and event rules (7) | The list in 3, the choice in 7 |

**The two documents disagree on numbers.** The feature list has dashboards,
business services, SLA and most reports in phase 9, and the plan has them in
phase 8. The plan's phase table wins, so they are phase 8. "NetFlow / sFlow /
IPFIX: Later" in the SNMP section is out of date: flows are phase 6.

## 4. Replacing v1 after phase 4 leaves a gap

The plan says v2 replaces v1 after phase 4. v1 has things v2 only gets later:

| v1 has today | v2 gets it in |
| --- | --- |
| Server agents with CPU, memory and disk | 5 |
| Reports as PDF, on a schedule | 8 (incident report in 5) |
| Dashboards, and public ones | 8 |
| Status pages | 8 |

**Suggested:** after phase 4, v2 takes over monitoring and alerting, and v1
keeps running with its alerts off for the rows above, until v2 has them. The
plan already wants v2 to accept v1's agents, so the phase 4 plan must include
receiving their data and storing server metrics. The owner decides when the
phase 4 plan is written.

## 5. Notes per phase

**4. Discovery, maps, cut-over**
- The map must never overlap boxes. Build the layout engine and its automated
  test (1, 10 and 100 sites) first, before any page.
- Config backup signs in to devices over SSH: it uses phase 3's credentials
  with their folder limits. It is the first time Sentinel starts a session on
  a device, so the threat model gets a section before it ships.
- Active Directory accounts join today's users with a source; roles and
  sites already fit.
- After a restore everything held in memory must be loaded again (#28).
  Today that is the check plan, rules, series ids, latest values and live
  updates; phase 2 adds alert channels and phase 3 profiles and credentials.

**5. Servers**
- 300 agents every 30 seconds is 10 reports a second, each with many
  results. That only fits with phase 3's one transaction per device.
- The answers "agent is down" and "SNMP is down" should be the same
  mechanism: one problem, the rest are symptoms.
- A virtual machine and its agent are one host. Matching by name alone will
  merge the wrong ones; use the machine's UUID and MAC first.

**6. Flows**
- Flows are matched to a port when they arrive and stored with the port's id,
  not looked up later by number.
- AI assistants act as the person they belong to, through the same API and
  permissions. API tokens are refused for sensitive changes today (`require_person`), which is right:
  approving stays with a person in the browser.

**7. Events**
- A trap and a poll about one port must meet in the same problem. The check
  name `Interface <ifName>` from phase 3 is that meeting point.
- An event from an unknown sender has no host, and every problem needs one.
  Keep such events as history, and offer to add the host.
- Situations build on `problems.root_id`; they add a group above it.

**8. Business services and reports**
- A problem always belongs to a host. A business service that opens its own
  problem gets a host row of its own kind, as Sentinel itself already has.
- **State history is kept for 1 year** (`retention.state_history_days`).
  Comparing years needs more. Keep a small daily availability record per host
  and check before the first install reaches a year (December 2027).
- Changing ports is the first write access. It needs its own credential
  kind, and `sentinel-snmp` stays read only: writing goes in a separate crate.

**9. Enterprise**
- Firmware watch needs clean version numbers. Phase 3 stores vendor, model
  and OS version as separate fields, next to the raw text.
