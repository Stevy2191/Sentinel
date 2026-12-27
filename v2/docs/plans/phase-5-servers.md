# Phase 5 build plan: servers

Status: **approved by the owner** (2026-12-24), started 2026-12-26 with the
owner's go, next to the last tasks of phase 4 (another account works on those).
It was written while phase 2 was being built, so it gets a small update
before work starts: tasks marked **(T)** depend on how the earlier phases
turn out, and "What earlier tests may change" says why. Source of truth for
scope: `v2/docs/plan.md` (phase 5 row, D3, D4, D14, "Security design") and
the phase 5 rows of `v2/docs/feature-list.md`. Read
[look-ahead.md](look-ahead.md) and
[phase-3-network-snmp.md](phase-3-network-snmp.md) first.

**What you get:** install one small program on a Windows or Linux server and
Sentinel shows its CPU, memory, disks, services, containers and waiting
updates, with sensible alerts already on. Connect a Proxmox or Nutanix
cluster once and pick the virtual machines you want. See which servers have
known vulnerabilities, worst first, and which update fixes them. After an
outage, one click makes the report for leadership.

**Exit criteria (from the plan):** the agent runs on 20 servers for 7 days
within its budget (under 2 % CPU, under 64 MB), and a 24-hour outage of the
Sentinel server loses no data. Added here:

- An agent that goes silent is one problem, not one per check.
- A revoked agent's next report is refused, and shows in the audit log.
- On five known machines, the vulnerabilities shown match what the
  distribution or Microsoft says, with no false alarm for a repaired package.
- An incident report made from a real phase 2 to 4 problem is good enough to
  hand to leadership without editing the facts.
- As in every phase: every page has its Help article, a security review is
  done, and the owner signs off.

## How to work this plan

Same rules as phase 1 (`phase-1-core-model.md`, "How to work this plan").
The differences:

- Branches are `p5/<task-id>-<short-name>` and PR titles start `P5-XX:`.
- Ask the owner again before the first merge of phase 5. The standing
  approval covered phases 1 and 2.
- Migrations: numbers 0200 to 0299 only (owner, 2026-12-26), so that they never
  meet those of phase 4. Take the next free one of these.
- Agent code is tested on Linux and on Windows in CI from the first task (A2).
- **No real server's output goes into the repo as it was.** Names, domains,
  addresses, serials, account names and software lists are scrubbed first,
  as for devices in phase 3.

Statuses: `todo`, `in progress (PR #n)`, `done`, `dropped (reason)`.

## What earlier phases already give us

- Host check mode `agent`, the stale sweep that notices a silent one, and the
  setting `agent.report_interval_seconds` (30 s), all from phase 1. The
  permission `servers.act` exists and does nothing yet.
- The tag group Patch group, and downtime that comes back ("2nd Tuesday,
  22:00 to 02:00") for a tag (phase 2).
- Actions, alert channels, the problem timeline, who was told and when, and
  problems that outlive a deleted host (phase 2). Ticketing for one desk,
  one ticket per problem (phase 2, D13).
- From phase 3: one poll with many results for several hosts in one
  transaction (B3), All data and inventory with history (B4, C5), thresholds
  with "full in N days" (B5, B6), profiles that offer and recommend checks
  (C1, C3), and credentials limited to folders (B1).
- From phase 4: the "found, add it?" list of discovery, IP address
  management, network tools with a "run from" field for each run, and
  host parents that say who set them. Everything there runs from the server; what needs
  an agent (Windows DHCP scopes, tools and outside checks from each site)
  comes here.
- v1's agent in `backend/cmd/agent`, for its tested reading of Linux, Windows
  and Docker values. Port the test cases with the logic.

## Decisions for this phase (change them here, in a PR, if wrong)

### How the agent talks to Sentinel

- **Agents sign what they send** (choice 1). At install the agent makes its
  own Ed25519 key pair; the private key never leaves the server it runs on.
  Each report is signed over its content, the time and a number that only
  goes up. This replaces the plan's mutual TLS, which a reverse proxy or
  tunnel cannot pass through. HTTPS stays required.
- **The server signs its answers too.** The agent learns the server's public
  key when it is installed and ignores instructions that key did not sign.
  So a proxy in between can block an agent, but not give it orders.
- **The agent only calls out.** It opens no port. It sends a report every
  30 s, and keeps one request waiting at the server, so Check now, a changed
  setting or a live view arrives within seconds. A waiting request is
  answered after 50 s at most, before common proxies give up on it.
- **Numbers are kept once a minute**, as averages of 10-second samples, with
  the highest value for CPU. States and the sign of life go with every report.
- **The host's clock is not trusted.** The server notes the difference with
  its own clock, corrects the times, and offers it as a check.

### Trust

- **A valid install token means trusted.** An expired or used token, a host
  that already has an agent, and a cloned machine wait for approval, and
  nothing they send is kept until then.
- **Clones are noticed, not guessed.** Each start of an agent has an id. When
  an earlier start speaks again after a later one, two machines have one key.
  Both then wait for a person, and Sentinel says which addresses they came
  from. (Changed in A3: the rising number alone would miss clones, or lock out
  a machine that went back to a snapshot.)
- **Revoking works at once.** It needs MFA, the next request is refused, and
  waiting requests are closed.
- **Tokens for many servers** (Group Policy, scripts) have a limit: how many
  hosts, how many days, which addresses, and which folder they land in
  (choice 2). One-time tokens stay the default.

### Light on the host

- The agent measures itself. Over 2 % CPU it slows down its own checks;
  heavy ones (software list, largest folders, SMART) wait while the host is
  busy. Over 64 MB it drops caches, then restarts itself and says so.
- CI fails when the program is larger than 12 MB, and a test measures CPU
  and memory over an hour on both systems.
- Offline, it keeps up to 24 hours on disk, at most 200 MB. At about 50
  values a minute a day is a few megabytes, so the limit is for hosts with
  hundreds of containers or services.

### After an outage

- **The newest report goes first**, so the host is seen as up at once. Then
  the backlog, at a pace the server sets, so 300 agents coming back together
  do not stop live checks.
- **Late results fill graphs and history but never alert.** A problem that
  came and went meanwhile appears in the host's history as "while Sentinel
  could not be reached".
- **When the agent is silent, there is one problem.** Every host with an
  agent gets an "Agent reports" check. All its other agent checks depend on
  it, go UNKNOWN and are symptoms. This is phase 3's "SNMP answers", reused.
  If the host itself is down, "Agent reports" is a symptom of that.

### Rights on the host

- **Linux:** its own user, no root. Things only root can read (machine UUID,
  SMART) are read by the installer once, or by a small helper with that one
  task. No Docker socket unless the Docker check is turned on, because that
  socket is as good as root; the Help article shows a read-only socket proxy.
- **Windows:** a service account of its own (`NT SERVICE\SentinelAgent`) in
  Performance Monitor Users and Event Log Readers, not LocalSystem. Microsoft
  documents that ordinary users may search for updates
  ([secured methods](https://learn.microsoft.com/windows/win32/wua_sdk/secured-methods-and-properties-in-the-wua-api)).
  A1 tests each value under this account.
- **Updating itself is a separate small service** that runs with more rights
  only for that moment, takes only signed packages, and does nothing else.
- **`unsafe` stays forbidden** in the workspace, with one exception: a crate
  `sentinel-winapi` for the Windows calls that have no safe wrapper. Every
  block says why it is sound, and nothing else goes in it.

### What the server may ask an agent to do

- **Looking is always allowed:** check now, top processes, largest folders,
  list services, ping, traceroute and port check.
- **Changing is off, twice** (choice 3). Restarting a service or running an
  approved script must be turned on when installing on that host **and** in
  Sentinel, needs `servers.act` and a fresh MFA, and is in the audit log.
- **There is no "run this command".** Scripts and plugins are files that an
  administrator put in the agent's own folder on that host. The agent
  refuses a file or folder that others can write to. The server can only
  name one; arguments from the server are refused unless the host's own
  settings allow them.
- One kill switch, a setting and an environment variable, stops everything
  that changes a host. Phase 8's port actions use the same one.

### Updates of the operating system

- **Sentinel reads and never installs.** It reports what the host itself
  would install, from wherever that host gets its updates (Microsoft, WSUS,
  Intune, a Linux mirror).
- **"No updates" must be proven.** If the last successful look is older than
  7 days or it failed, the check is UNKNOWN and says why. It is never OK.
- **Looking has a cost outside the agent.** On Windows the search runs in a
  Windows process that is not counted in the agent's 2 %. So it runs once a
  day, at a random time in the night, and not while the host is busy.

### Hypervisors and hardware

- **Read-only accounts, from the Sentinel server.** No agent goes inside a
  hypervisor. New crate `sentinel-virt`, one interface for all kinds.
- **A virtual machine and its agent are one host.** Matching is by machine
  UUID, then MAC address. A matching name is only a suggestion that a person
  confirms. UUIDs are compared in both byte orders, because hypervisors and
  operating systems disagree on it.
- **Nutanix through Prism Central's v4 API only** (choice 4). Nutanix says
  its older APIs become deprecated and unsupported from a release planned
  for the last quarter of 2026
  ([announcement](https://www.nutanix.com/blog/announcing-the-v4-api-and-sdk-general-availability-in-pc-2024-3-aos-7-0)),
  and v4 is not offered on Prism Element. So the feature list's fallback to
  Prism Element would be built on something that is going away.
- **Hardware health over Redfish.** IPMI over the network hands out password
  hashes by design, so it is only for hardware without Redfish, and off
  unless chosen.

### Reports

- **Facts come from Sentinel, words from people.** A draft reads live data.
  Making it final copies all facts into the report, which then never changes,
  also when hosts are deleted or data ages out. A correction is a new version.
- **PDF and Word are made in the server** with no browser and no outside
  service. PDF with [Typst](https://docs.rs/crate/typst-as-lib/latest), a
  typesetting library in Rust; its helper crate says that its interface may
  still change, so it is pinned and wrapped. Word with docx-rs (A1).

## Systems the agent runs on

One Linux program for 64-bit Intel and AMD (amd64) and ARM (arm64) that needs
no libraries from the distribution. It does need systemd.

| System | Install | Monitoring | Waiting updates |
| --- | --- | --- | --- |
| Debian, Ubuntu, Proxmox VE, 64-bit Raspberry Pi OS | `.deb` | yes | yes (apt) |
| RHEL, Rocky, AlmaLinux, Oracle Linux, Fedora | `.rpm` | yes | yes (dnf) |
| SUSE and openSUSE | `.rpm` | yes | yes (zypper) |
| Arch | install command | yes | yes (pacman) |
| Other systemd distributions | install command | yes | no |
| Alpine and others without systemd; 32-bit systems | not planned | ping, ports, SNMP | no |
| Windows Server 2016 and newer | MSI | yes | yes |

- CI tests the current Debian, Ubuntu LTS, one RHEL-family release (8 or
  newer), openSUSE and Arch, in containers for the update lists and in a
  virtual machine for the service itself. SUSE Linux Enterprise needs a
  subscription, so it is tested through openSUSE and SUSE's free base image.
  The rest should work, but is only promised once tested.
- Where updates cannot be read, the host page says so, and a change ticket
  lists the server as "updates not known". It never counts as up to date.

## Room in the database

Phase 3 plans for about 139,000 of the 150,000 value series in D2. A server
with 3 disks and 2 network cards needs about 50, so 300 servers need 15,000,
and virtual machines without an agent a few thousand more. That is about
**158,000, over D2's figure**. The limit is a design target and not a hard
stop, so J1 tests with 175,000. As in phase 3, per-core CPU, processes and
the like keep only the current value and its 24-hour range until someone
chooses Graph. These are estimates, to be corrected with phase 3's J1.

## Tasks

Each row is one PR unless it says otherwise. Page tasks include the Help
article, loading, empty and error states, and a browser test. **M** is Must
and **S** is Should, as in the feature list.

### A. Groundwork

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| A0 | Copy the page designs from the canvas into `v2/docs/mockups/phase-5/`, names scrubbed; draw the missing ones (see "Page designs") and show those to the owner before they are built | none | M | todo |
| A1 | Spikes, findings in `v2/spikes/README.md`: every Windows value under the service account, also on a domain controller; what a Windows Update search costs, and whether the offline search returns Windows's own last look; signed requests and a 50 s wait through Nginx Proxy Manager and a Cloudflare Tunnel; Word and PDF output; Redfish, Proxmox and Prism Central v4 with read-only accounts; tools to build an MSI and their license terms (WiX now has a [maintenance fee](https://docs.firegiant.com/wix/osmf/)) **Done without test machines:** Word, PDF, the MSI tool, the wait behind nginx | none | M | in progress |
| A2 | Build and CI: agent for Linux amd64 and arm64 (one static program, no libraries needed) and Windows amd64; tests on both systems; size limit; `sentinel-winapi` with its own rules. Rust's Windows builds need [Server 2016 or newer](https://doc.rust-lang.org/stable/rustc/platform-support/windows-msvc.html) (choice 5) | none | M | done |
| A3 | Wire types in `sentinel-core`: enroll, report, wait, instruction, late data; version numbers so that a newer server speaks with older agents; size limits; fuzz tests | none | M | done |

### B. Agent and server speak

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| B1 | Enrollment: keys, one-time and limited tokens, host made or matched (UUID, MAC, then a suggestion by name), Waiting for approval, clones, revoke, move to a new key; audit log | A3 | M | done |
| B2 | Reports **(T)**: signature, rising number, clock difference, limits per agent; one transaction per report through phase 3's path; a full queue answers "later" and the agent keeps the data | B1 | M | done |
| B3 | Agent core: schedule, sampling, own budget, settings from the server, clean stop, log; service on systemd and Windows | A2, A3 | M | done |
| B4 | Buffer on disk: survives a crash and a full disk, 24 hours, 200 MB; newest first, then the backlog at the server's pace; late data never alerts | B2, B3 | M | done |
| B5 | The waiting request: Check now, changed settings within 5 seconds, one-off jobs with time and size limits | B2, B3 | M | done |
| B6 | "Agent reports" check with its automatic dependency; the alert says when the host was restarted or shut down on purpose; host check mode chosen by itself: ping when Sentinel can reach the host, else the agent | B2 | M | done |
| B7 | Load test tool: 300 agents, and all of them returning after 24 hours | B4 | M | done |

### C. Install, update, remove

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| C1 | Linux: `.deb`, `.rpm` and one install command; own user; `sentinel-agent status` tells in plain words what is wrong (name, certificate, proxy, clock, token, waiting) | B3 | M | done |
| C2 | Windows: MSI with server and token, quiet install, Group Policy; the token never stays readable in a log or the registry | B3 | M | todo |
| C3 | Signed releases: agent packages signed with a release key that is **not** on the Sentinel server, so a break-in there cannot send software to every server; the packages ship inside Sentinel's image, so no internet is needed; Windows code signing (choice 6); how to replace the key | A2 | M | todo |
| C4 | Self-update: Update one, a test group, then all, spread out; back to the old version by itself when the new one has not reported within 5 minutes | C1, C2, C3, B5 | M | todo |
| C5 | Uninstall from Sentinel ("Remove from host") and on the host; the host keeps its history | B5 | M | todo |
| C6 | Replace v1's agents **(T)**: v1's agent cannot update itself, so `plan.md`'s "through self-update" will not work. The new installer finds the v1 agent and removes it once the host reports to v2 and a person says so; v1's thresholds for that server are offered for the new checks; a list shows which servers still run v1's. When it is empty, v1 can be switched off for servers | C1, C2 | M | todo |

### D. What the agent reads

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| D1 | System values on both systems: CPU with per core, steal and waiting for disk; load, memory, swap, disk space, inodes, disk speed and delay, network, uptime, processes, signed-in users, clock difference | B2 | M | Linux done, Windows with C2 |
| D2 | Profiles for Linux and Windows Server **(T)**: found, recommended and default thresholds, in phase 3's format. By default: CPU, memory, disks with "full in N days", services set to start by themselves, failed units, restart, updates | D1 | M | Linux done; Windows with C2, services and failed units with D3 and D5, updates with F1 |
| D3 | Found on the host: file systems, network cards, systemd units, Windows services, containers, listening ports; new and gone go through phase 3's service changes. Temporary and per-user things are left out by default | D2 | M | todo |
| D4 | Hardware and software inventory with history: CPU, memory, disks, cards, BIOS, serial; installed packages and programs, sent only when they changed (Must since K needs them) | D1 | M | todo |
| D5 | Linux: failed units, RAID, SMART, time sync | D2 | M | todo |
| D6 | Windows: event log checks (count or match, with filters), performance counters, IIS sites and pools. Shipping the logs themselves stays in phase 7 | D2 | M | todo |
| D7 | Windows roles: AD replication, DNS server, DHCP server; DHCP scopes feed phase 4's IP address management | D6 | M | todo |
| D8 | Docker: containers up or down, restarts, CPU and memory each, image age; off until turned on | D2 | M | todo |
| D9 | Process checks: count, CPU and memory by name | D1 | M | todo |
| D10 | Log file watch: pattern, lines around it, follows rotated files | D2 | S | todo |
| D11 | Databases: connections, locks, age of the last backup, replication. SQL Server signs in with the agent's own account, PostgreSQL and MySQL over the local socket, so there is **no password to store** in the usual case; otherwise it is entered on the host and stays there. SQL Server uses [tiberius-ng](https://docs.rs/crate/tiberius-ng/latest), a community continuation of a driver that is no longer maintained: pinned and wrapped. Built as a separate program if it breaks the size limit. Oracle: choice 7 | D2 | M | todo |
| D12 | Files and folders (owner, 2026-12-26): is it there, age of the newest, size, how many. Names, sizes and times only; the agent never reads what is in a file for this. Paths are typed on the server's page, with what was found shown before saving | D2 | M | todo |
| D13 | Scheduled jobs (owner, 2026-12-26): systemd timers and Windows scheduled tasks with their last run and its result; warns when one fails or does not run. Cron keeps no result, so a line in the crontab gets a short command in front that tells Sentinel | D2 | M | todo |

### E. Your own checks, tools and actions

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| E1 | Local checks: a script prints `0 "Name" metric=1 Text`, each line is a check | B5, D3 | M | todo |
| E2 | Nagios plugins on the agent: folder, schedule, time limit, values into graphs; the whole process tree is stopped at the limit; the plugin checks that the Nagios import (phase 2, G1) set aside get a place to run | E1 | M | todo |
| E3 | Nagios plugins "from the server" run on an agent of your choice (choice 8) | E2 | M | todo |
| E4 | Network tools from an agent: ping, traceroute, port check, limited to addresses that the host's settings allow (v1's rules and tests) | B5 | M | todo |
| E5 | Checks from several places: a website or service checked from the server and from chosen agents, to tell "down" from "down from here"; Outside services and NetPath (phase 4) use it for "from each site" | E4 | S | todo |
| E6 | Looking on the host from a problem: top processes, largest folders, services; results go in the timeline | B5 | M | todo |
| E7 | Changing: restart a service, run an approved script, also as a step of an action; both switches, kill switch, MFA, audit (choice 3). Last of this list, after its part of the threat model | E6 | M | todo |
| E8 | Live view: one value a second for 10 minutes, then it stops by itself | B5 | S | todo |
| E9 | Internet speed test (owner, 2026-12-25): download, upload and latency of an internet line, by a button on the circuit (phase 3, F1) or on a schedule; off by default, a few runs a day at most, since each run fills the line. Runs from the server for its own line, or from an agent at a site for that site's line (built on E4). Results graphed on the circuit against the speed entered there; warn when the line stays well under it. Settle before building: which test service (its terms must allow automated tests; a self-hosted test server is an option) and how the page shows that a result is capped by the testing machine's own connection | E4 | M | todo |

### F. Updates and change tickets

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| F1 | Updates on Linux: waiting packages, security ones apart, restart needed; apt, dnf, zypper and pacman, from what the host already knows, without root. Arch: the agent refreshes a copy of the package lists in its own folder and never the host's (refreshing those without upgrading breaks Arch systems); Arch does not mark security updates, so K3 does. openSUSE Tumbleweed and Arch replace everything at once, so they count packages and not patches. One PR for apt and dnf, one for zypper and pacman | D2 | M | todo |
| F2 | Updates on Windows: waiting updates with KB number and kind, last look, last installed, failed ones with their error, restart pending | D2, A1 | M | todo |
| F3 | Default checks: a security update waits longer than 30 days, a restart is pending longer than 7 days, the last look failed. One check per host, not one per update | F1, F2 | M | todo |
| F4 | Updates page: hosts by patch group, what waits, for how long, what failed; filters, CSV | F3 | M | todo |
| F5 | One change ticket per patch group and window: opened ahead with what is planned, and the result per server added afterward. Off until someone turns it on | F4 | M | todo |
| F6 | Option, off by default: the ticket waits for approval, and only an approved window becomes planned downtime | F5 | S | todo |

### G. Hypervisors, hardware and storage

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| G1 | `sentinel-virt`: a cluster as a collector, credentials limited to folders **(T)**, certificates (also self-made ones, pinned on first use after a person confirms), limits, recorded answers for tests | phase 3 B1, B3 | M | todo |
| G2 | Proxmox: quorum, nodes, virtual machines and containers, storage, ZFS and Ceph, backup results, high availability, waiting updates; a token with the PVEAuditor role. Reading waiting updates may need more than that role on older versions; then it is left out and the page says so | G1 | M | todo |
| G3 | Nutanix: clusters, nodes, machines, storage containers, controller machines, "can it lose a node", replication, its own alerts | G1 | M | todo |
| G4 | One machine, one host: matching, node and cluster on the host page, moves in its history, the node or cluster as parent (never replacing one set by hand), "what goes down with this node" | G2 or G3, B1 | M | todo |
| G5 | Add machines from the hypervisor **(T)**: list with suggested checks, add many at once; new ones as "found, add it?" or by themselves into a folder; one that was shut down on purpose or deleted is flagged and is not an outage | G4 | M | todo |
| G6 | VMware and Hyper-V on the same interface, one PR each | G4 | S | todo |
| G7 | Hardware health over Redfish (iDRAC, iLO and others): fans, power, temperature, RAID, also with the system off; tied to the server's host | phase 3 E1 | M | todo |
| G8 | Storage boxes: Synology first, then NetApp; health, space, delay | G1, phase 3 C1 | S | todo |

### H. Reports

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| H1 | Incident report, engine **(T)**: from one problem with its symptoms, or several picked together; times, hosts, sites, who was told, notes, quick actions, tickets, one chart; draft, final, versions; only hosts that the reader may see | phase 2 | M | todo |
| H2 | PDF and Word, with logo and organization name from Settings; the same facts as on the page, also in the time zone; readable in black and white | H1, A1 | M | todo |
| H3 | Follow-up actions: owner, date, ticket number, done; open ones stay listed until done | H1 | M | todo |
| H4 | Incident summary of a month or quarter: count by severity and site, outage time, times to acknowledge and resolve against the period before, top causes, open follow-ups; sent on a schedule through phase 2's delivery | H2, H3 | M | todo |
| H5 | Read-only link to a problem or incident report: 1 hour to 7 days, can be ended, in the audit log, never lists more than that one item | H1 | S | todo |
| H6 | Missing checks ("Monitoring gaps" until 2026-12-26): a server without a disk check, a switch without uplink alerts, no parent, no owner, no agent; each with a button that fixes it | D2 | S | todo |

### K. Security view

Asked for by the owner on 2026-12-24. How it works is under "Known
vulnerabilities" below.

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| K1 | Spike on real data: OSV records for each distribution, the KB numbers and fixed builds in Microsoft's monthly files, size in the database, and how many findings are false on five known machines | A1 | M | todo |
| K2 | Vulnerability data: download, check, keep only the systems in use, daily changes, age shown; import from a file for an install without internet. Built for servers now and network devices in phase 9 | K1 | M | todo |
| K3 | Matching for Linux, with each distribution's own fixed versions and its own way of comparing versions; the kernel that is running, not only the one installed | K2, D4 | M | todo |
| K4 | Matching for Windows: the build that is running against the build that fixes it, and the waiting updates of F2 | K2, F2 | M | todo |
| K5 | Findings: opened and closed with dates, exploited ones first, accept one with a reason and an end date, new permission, one check per host, one message for a new exploited one | K3 or K4 | M | todo |
| K6 | System out of support, also for servers without an agent | K5 | M | todo |
| K7 | The other basic settings (see the table below), each with why it matters and how to fix it | D3, D5, D6 | S | todo |

### L. Media and game servers

Asked for by the owner on 2026-12-27: everything a media server can say about
itself, as with a server that has the agent, not only up or down. How it works is
under "Media and game servers" below. Nothing is installed on them.

| ID | Task | Needs | | Status |
| --- | --- | --- | --- | --- |
| L1 | Spike on real servers, findings in `v2/spikes/README.md`: what Silo, Jellyfin and Plex answer, with which key and from which version; what stays closed to Silo's monitoring permission; recorded answers for tests, scrubbed | none | S | in progress; done on test servers, open: a real one with somebody watching |
| L2 | Base: a media server as a collector (one poll, many results), its key as a credential limited to folders, addresses without HTTPS (see below), one set of values for all of them, limits on what is read | L1, phase 3 B1, B3 | M | todo |
| L3 | Silo | L2 | M | todo |
| L4 | Jellyfin | L2 | S | todo |
| L5 | Plex | L2 | S | todo |
| L6 | Game server check: Steam's server query over UDP, straight to the server and without a Steam key. Up or down, answer time, name, map, players and the limit, players as a graph. Tries the usual other ports when the given one is silent. Option: Steam lists it, which needs a key | none | S | todo |
| L7 | Emby (owner, 2026-12-27) | L4 | S | todo |
| L8 | Audiobookshelf (owner, 2026-12-27) | L2 | S | todo |
| L9 | Navidrome (owner, 2026-12-27) | L2 | S | todo |
| L10 | Media automation, first part: Sonarr, Radarr and Prowlarr, which are built alike. The problems they report themselves, queue and stuck downloads, missing titles, space, late tasks, indexers that fail. Reads only (owner asked for it, 2026-12-27) | L2 | M | todo |
| L11 | Media automation, second part: Seerr. Up or down, version, requests waiting and failed, open issues, tasks (owner asked for it, 2026-12-27) | L10 | S | todo |

### I. Pages

| ID | Task | Design | Needs | Status |
| --- | --- | --- | --- | --- |
| I1 | Agents, a tab of Hosts: waiting for approval first, list, version, own CPU and memory, install and uninstall help per system, revoke, update | Agents | B1 for a first version; C4, C5 to finish | Started: list, approval, revoking, new key; updating with C4 |
| I2 | Hosts > Add host > Server: pick the system, copy the command, watch it arrive, choose what to watch, add your own checks (also later, on the server's page) | [add-server.png](../mockups/phase-5/add-server.png), [add-check.png](../mockups/phase-5/add-check.png) | C1, D3; D9, D10, D12, D13, E1 to finish | Started: Linux, and what the agent offers; Windows with C2, own checks with D9 to D13 and E1 |
| I3 | Host page for a server: tiles, disks with forecast, services, containers, updates, inventory, live view; only what this host has | Host detail; server parts to be drawn | D2, D3 | todo |
| I4 | Problem page for a server, with the looking and changing actions | Problem detail: disk full | E6 | todo |
| I5 | Updates, with the next patch nights and their tickets | To be drawn | F4, F5 | todo |
| I6 | Virtualization: clusters, nodes, machines; adding a cluster and picking machines | To be drawn | G5 | todo |
| I7 | Reports: the page with its Incidents part, the incident report editor, the viewer. The other report kinds appear in phase 8, not as empty cards | Reports, Incident report, Report viewer | H1 to H4 | todo |
| I8 | Missing checks, a tab of Hosts, and the end of a shared link as a visitor sees it | [missing-checks.png](../mockups/phase-5/missing-checks.png); link to be approved | H5, H6 | todo |
| I9 | Security: servers with exploited vulnerabilities first, then by severity; by vulnerability ("which servers have this one?") and by server; which update fixes it; a Security part on the host page | To be drawn | K5 | todo |
| I10 | Host page for a media server: who is watching, bandwidth, library totals, space, health, tasks, errors; only what this one reports. Hosts > Add host has Media server, Media automation and Game server as choices of their own; a game server is not a media server (owner, 2026-12-27) | To be drawn, shown to the owner first | L3 for a first version; L4 to L11 to finish | todo |

### J. Finish

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| J1 | Scale run for 72 hours: 300 test agents next to phase 3's 500 devices, 175,000 series; then Sentinel off for 24 hours: nothing is lost, live checks stay on time during the catch-up, and no false alert goes out | B7, D, G | todo |
| J2 | Footprint run: 20 real servers for 7 days (choice 10), Windows and Linux, one busy, one with many containers | C, D | todo |
| J3 | Phase security review: threat model for agents, updates, hypervisor accounts, shared links and scripts; try a stolen token, a replayed report, a clone, a changed package, changed vulnerability data, a hostile agent, and a Sentinel server that was taken over; `cargo audit`, `cargo deny`, `npm audit` | all | todo |
| J4 | Owner sign-off: every phase 5 page with real servers; update the "Phases" line in `v2/CLAUDE.md` and the mutual TLS wording there and in `plan.md` | J1 to J3 | todo |

## Change tickets for updates (F5 and F6)

Decided by the owner on 2026-12-24 (choice 9), and made smaller on
2026-12-26: what is needed is to know when servers have updates, and a ticket
that documents that they were installed. So there are no pages about "patch
rounds", and that name is not used.

1. **Before.** Patch group A has the window "2nd Tuesday, 22:00 to 02:00".
   Three days earlier (the default; a setting) Sentinel opens **one** change
   ticket for the group. It lists each server, the updates it needs, the
   window, and who looks after the servers. If nothing is waiting, no ticket
   is opened.
2. **The window is planned downtime**, so patching alerts nobody.
3. **The list is final when the window opens.** Updates that appear later
   belong to the next ticket.
4. **After.** Two hours after the window Sentinel adds what happened to the
   ticket: updated, still needs a restart, failed (with the error), or did
   not report. A person closes the ticket.

**Approval is an option, off by default (F6).** When it is on, Sentinel reads
the answer from the ticket: an approval if the desk has them (Zoho Desk's
interface lists a ticket's approvals), or a status you choose, such as
"Approved". Not approved in time: no downtime, a note on the ticket, a message
to the group's owner, and alerts work as always.

What it needs from others: phase 2's ticketing ties a ticket to a problem, so
F5 lets one belong to a patch group's window as well; with F6, phase 2's
downtime series needs a "waits for approval" state. Phase 7's unplanned change
detection and phase 8's change calendar then read the same windows. PRISM gets
it through the same layer. Someone's own patch tool does the installing;
Sentinel only looks.

## Known vulnerabilities (K)

**The agent looks, the server compares.** The agent sends its list of
installed packages, the running kernel or Windows build, and the waiting
updates, which it has anyway. The Sentinel server matches that against
vulnerability data. The agent probes nothing and needs no more rights, and a
new vulnerability shows up on every server within a day without asking them
again. **Nothing about your servers leaves Sentinel:** it downloads whole
data files instead of asking a website about each package.

| Data | For | Notes (checked 2026-12-24) |
| --- | --- | --- |
| [OSV](https://google.github.io/osv.dev/data/), whole files per distribution, no account | Debian, Ubuntu, RHEL, Rocky, AlmaLinux, SUSE, openSUSE | The distributions' own fixed versions. 7 to 95 MB packed each, but Ubuntu nearly 1 GB; after the first time only what changed |
| Arch's own security tracker | Arch | One small file |
| The host's own update lists | Fedora, Oracle Linux | Not in OSV; the waiting security updates name the vulnerabilities they fix |
| [Microsoft's monthly security files](https://www.microsoft.com/en-us/msrc/blog/2021/02/continuing-to-listen-good-news-about-the-security-update-guide-api), no key needed | Windows Server, and Microsoft programs that Windows updates | K1 confirms the KB and build fields |
| [CISA's list of exploited vulnerabilities](https://github.com/cisagov/kev-data) | All | 1,867 entries, free to use, updated on weekdays |

- **Why the distribution's own versions.** Debian, Red Hat and others repair
  an old version without raising its number, so comparing with the number in
  a general database gives false alarms by the dozen. The general American
  database (NVD) also stopped describing most new entries in detail in
  [April 2026](https://www.nist.gov/news-events/news/2026/04/nist-updates-nvd-operations-address-record-cve-growth).
- **Order:** exploited now (CISA), then the distribution's or Microsoft's own
  severity. No invented score. Each finding says which update fixes it, "fixed
  after a restart", or "no fix yet".
- **Alerts stay few.** One check per server. By default it warns only for a
  vulnerability that is being exploited and has a fix. A new one on 12
  servers is one message. Everything else waits on the page for the next
  patch night.
- **Change tickets (F5) use it:** the change ticket marks updates that fix an
  exploited vulnerability. It does not list the open ones, because more
  people read the help desk than may see findings.
- **Who may see it.** The list is a map for an attacker. A new permission,
  "See vulnerabilities", is given to administrators only at first; site
  limits apply. Findings never appear on the TV wall, status pages, shared
  links or in alert texts to shared channels (those say how many, and link).
  Exporting them is in the audit log.
- **Without internet** the server can take the files from a USB stick or a
  share. When data is older than 7 days, the page says how old, and the check
  turns UNKNOWN. A server that sent no package list is "not checked", never
  "clean".

**What it cannot see**, said on the page and in Help:

- Programs that did not come from the distribution or Microsoft: Chrome,
  Java, Adobe, line-of-business software, anything unpacked by hand. They are
  listed in the inventory, without a verdict.
- What is inside containers, and libraries inside your own applications.
- Flaws in websites, weak passwords, and most wrong settings.
- "No fix yet" for RHEL, Rocky, AlmaLinux and SUSE: their data lists a
  vulnerability only once it is fixed. Debian's lists both.
- Fixes that Ubuntu only gives to Ubuntu Pro are shown as such.
- Proxmox: the Debian part is covered, Proxmox's own kernel and tools are not.

So it answers "are we behind on known holes?" It does not replace a
vulnerability scanner that tests from outside, or a penetration test.

**Basic settings (K6, K7)**, read cheaply by the agent, no changes made:

| Check | Linux | Windows |
| --- | --- | --- |
| System no longer gets security updates | yes | yes |
| Firewall off | yes | yes, per profile |
| Risky service open to the network (telnet, FTP, databases, remote desktop without network sign-in) | yes | yes |
| Old file sharing (SMBv1) on | no | yes |
| SSH lets root in with a password | yes | no |
| Antivirus off or its data older than 7 days | no | yes (Defender) |

**Out of support also without an agent.** The first check in the table works
for every server whose system Sentinel knows: from the agent, SNMP, the
hypervisor, or what a person entered. The end dates ship with Sentinel and
are updated with it. Paid extended support can be noted per server with its
own end date. Without an agent the page shows this and says that the
vulnerabilities themselves were "not checked".

**With network devices in phase 9:** one database and one Security page.
Phase 9 adds the makers' own advisories for switches and firewalls, matched
on the exact version that phase 3 stores. Its row said NVD, which is no longer
a good base for that.

## Media and game servers (L)

What each can report, tried on test servers on 2026-12-27; how is in
`v2/spikes/README.md` (L1). Silo's column is for the read-only key.

| | Silo | Jellyfin | Plex |
| --- | --- | --- | --- |
| Who is watching | Yes | Yes | Yes |
| Transcodes, bandwidth per stream | Yes (fields seen, not tried) | Yes | Yes (documented, not tried) |
| Bandwidth sent, over time | Yes | No | With Plex Pass |
| Playback history | Yes | No | Yes |
| Library totals | Titles per library; files and size by adding up the pages | Films, shows, episodes | Number and size per library |
| Disk space | Yes | Free and used per library | No |
| CPU and memory | Yes | No | With Plex Pass |
| Tasks and scans | Full key only | Yes | Yes |
| Errors | Number in 24 hours | Activity log | No |
| Version | Yes, as a commit | Yes | Yes, and a waiting update |
| Uptime, database health | Yes | No | No |

- **Silo** ([siloserver.org](https://siloserver.org/)) has a permission for keys made for
  this, [`admin:monitor:read`](https://github.com/Silo-Server/silo-server/pull/3182):
  read only, and without paths, logs and settings. Start with that one; a full
  administrator's key can also change things. Current versions let a person choose
  it on the page where the key is made, although Silo's documentation still says that
  only the API can; the Help article shows where. It is a pre-release:
  a field that is gone gives "not reported", never an error for the whole server.
- **Jellyfin and Plex:** a Jellyfin key can change everything (tried), and for Plex no
  read-only token was found. The page says so where the key is entered, and Sentinel
  only ever sends requests that read.
- **Emby, Audiobookshelf and Navidrome** answered on empty test servers. Emby is asked
  nearly the same questions as Jellyfin. Navidrome gives its totals and last scan only
  when its metrics are turned on. Not tried with somebody listening.
- **Sonarr, Radarr, Prowlarr and Seerr** are not media servers, so they get a choice of
  their own. The key of the first three can change everything (tried), and Seerr's key
  acts as its administrator (its code). Seerr answers only its version until it is set up.
- **What a service does not report comes from the agent** on the same machine (D1). They
  are one host when a person says so; an address alone does not prove it.
- **HTTPS.** Website checks refuse to send a password without it, and media servers at
  home often have none. L2 proposes how to handle that, and the owner decides.
- **Who watches what is private.** Names, titles and addresses of viewers are for people
  with a permission, never in alerts, and L2 proposes how long they are kept.
- **Game servers, next to Uptime Kuma** (its code, commit 45eaf9d). It has two checks:
  "Steam Game Server" looks the public address up in Steam's list, with a Steam key,
  and "GameDig" asks the server itself. Both keep only up or down, the name and the
  time. We ask the server itself, and keep players and map too.
- **Games that do not answer Steam's query**, Minecraft for one, are not in this phase.

## Order and parallel work

1. **Groundwork and engine:** A1 to A3, B1 to B6. One thread. A0 beside it.
2. **First thing to try: one Linux and one Windows server.** C1, C2, D1, D2,
   a first I1, I2 and I3. The owner installs it in the homelab.
3. **Next to each other from there**, each with something to try at its end:
   - the agent's checks: D3 to D9, D11, E1 to E4, E6, B7, C3 to C6;
   - updates: F1 to F6, I5;
   - hypervisors and hardware: G1 to G5, G7, I6. Needs no agent until G4;
   - reports: H1 to H4, I7. Needs nothing from this phase except A1's
     findings, so it can also **start first** if leadership reports are
     wanted sooner.
   - media and game servers (owner, 2026-12-27): L1 to L11 and I10, once the Linux agent
     can be installed from Sentinel (C1, D1, D2, I1, I2). Silo first, then
     Jellyfin, Emby, Plex, Audiobookshelf, Navidrome, the game server check (L6), and
     media automation (L10, L11). It does not wait for Windows.
4. **Then the security view:** K1 to K6 and I9, once D4, F1 and F2 are in. It
   comes at the end of this phase, so it does not hold up the first servers.
5. **E7 last of the Musts**, after its threat model.
6. **Shoulds** (D10, E5, E8, G6, G8, H5, H6, K7) fill gaps
   and can slip without holding up J.

J2 needs 7 days on real servers and J1 four days on a test machine. Start J2
as soon as C and D are in.

## Issues that become named tests

| Issue | What must hold | Task |
| --- | --- | --- |
| #17 | The agent does not touch the Docker socket unless that check is on | D8 |
| #64 | An agent accepts a server with its own certificate only if it is the one from the install | B1 |
| #70 | A day without the server loses nothing; an update that fails goes back by itself | B4, C4 |

Plus: Sentinel restored from a backup still knows its agents, and their
rising numbers do not lock them out (B2).

## What earlier tests may change

| Comes from | What may change here |
| --- | --- |
| Phase 2: does the owner like how alerts and downtime work | Default checks (D2, F3), the "Agent reports" severity, F6's downtime |
| Phase 2: ticketing against a real desk | F6: approvals, statuses, who gets the ticket |
| Phase 2: what the problem timeline looks like after real outages | H1: which entries belong in a report for leadership |
| Phase 3: one transaction per device, series count, thresholds | B2, D2, "Room in the database" |
| Phase 3: credentials and profiles in real use | G1, D2 |
| Phase 4: the "found, add it?" list, network tools | G5, E4, E5 |
| Phase 4: what happens to v1 at the cut-over | C6. The phase 4 plan suggests that v1 keeps its own agents and its server alerts until this phase, and builds no receiver for them. If the owner decides otherwise there, v2 keeps taking v1's agent data until the last v1 agent is gone |

## Page designs for this phase

A0 copies the locked designs from the owner's canvas: Agents, Add device,
Host detail, Problem detail: disk full, Reports, Incident report, Report
viewer. They show things from later phases (business services, SLA, status
page, traffic by application): leave those out without leaving holes. The
Agents design says "certificate"; with choice 1 it is the agent's key.
Explanatory lines in a design are notes for the builder, not text for the
page.

The owner's changes since then win: Add host starts with "What do you want to
monitor?", a page shows only what fits the kind of host, and long lists are
50 rows per page in a box of fixed height.
Whatever has to do with monitoring hosts is reached from Monitor > Hosts, so
that nobody has to search for it (2026-12-26). Discovery stays in Configure.

**No design yet**, to be drawn in A0 and shown to the owner first: the server
parts of the host page, Updates and its change ticket, Security, Virtualization, a
shared link's page, the page of a media server.

| Help article | Covers |
| --- | --- |
| `install-the-agent.md`, `agent-group-policy.md` | Windows, Linux, many servers at once, behind a proxy or tunnel |
| `agents.md`, `agent-not-reporting.md`, `remove-an-agent.md` | Approval, revoke, updates, what to do when one is silent |
| `old-windows-servers.md` | Watching servers that cannot run the agent |
| `server-checks.md`, `windows-roles.md`, `docker.md`, `database-checks.md` | What is watched and what the alerts mean |
| `local-checks.md`, `nagios-plugins.md`, `server-actions.md` | Your own scripts, and turning on changes |
| `os-updates.md`, `change-tickets.md` | Waiting updates, change tickets |
| `known-vulnerabilities.md`, `server-settings-checks.md` | What is checked, what cannot be seen, who may look |
| `proxmox.md`, `nutanix.md`, `hardware-health.md` | The read-only account in each, adding machines |
| `media-servers.md`, `game-servers.md` | Making the key in each, what is read and what is not |
| `incident-reports.md`, `incident-summary.md`, `share-a-link.md` | Reports for leadership |
| `moving-from-v1-agents.md` | Replacing the old agent |

## The owner's choices

All settled by the owner on 2026-12-24.

1. **How agents prove who they are.** The plan says mutual TLS, which does
   not pass through a reverse proxy or tunnel. Decided: each agent signs
   its reports with its own key. Approving and revoking work the same.
2. **One token for many servers** (Group Policy). The design has only
   one-time tokens, which cannot be used for that. Decided: allow a token
   with a limit on hosts, days and addresses. One-time stays the default.
3. **Restarting services and running approved scripts from Sentinel.**
   Decided: build it, off by default, turned on per server at install.
4. **Nutanix only through Prism Central.** Decided: yes. A cluster without
   Prism Central then gets SNMP and ping only.
5. **Servers older than Windows Server 2016.** The agent cannot run there.
   Decided: watch those with ping, ports and SNMP. CPU, memory and disk
   space come along without new code: Windows has its own SNMP service, which
   phase 3 reads like any other device, and for a virtual machine the
   hypervisor reports CPU and memory (G2, G3). That SNMP service only speaks
   the unencrypted version 2c, so set it to read only and to answer
   Sentinel's address alone; the Help article shows how. Do not build the
   sign-in from outside (WinRM), which needs a powerful password stored in
   Sentinel; that row moves to Later. The security view marks them as out of
   support.
6. **Signing the Windows installer.** Unsigned, Windows warns when someone
   opens it. Decided: unsigned in the homelab, and signed before it goes on
   production servers, with Microsoft's signing service (about $10 a month) or
   SignPath, which is free for open source projects that qualify
   ([options](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options)).
   Self-updates are always signed with our own key, whatever the answer.
7. **What moves out, to keep the phase finishable.** Decided: the status
   page editor and the outage heatmap to phase 8, where the things they show
   are built; a shared link to a dashboard likewise (links to problems and
   reports stay here); Oracle to Later, because it needs Oracle's own software
   (a Nagios plugin works until then); hardware without Redfish (IPMI only)
   to Later. Business services and SLA lines join the incident report in
   phase 8.
8. **Nagios plugins without an agent.** The feature list says they run on
   the Sentinel server. Its image has no shell and cannot start programs, on
   purpose. Decided: keep it that way, and run them on an agent, which may
   be one on the machine that hosts Sentinel.
9. **Change tickets for updates.** Decided: yes, F5 and F6 as
   described above. One ticket per patch group and window, opened 3 days
   ahead. Changed on 2026-12-26: no patch round pages, and approval is
   an option that is off by default.
10. **Where to test.** Decided: homelab first, with at least one Windows
    server, one Linux server, one Docker host and Proxmox. Then a group of
    less important servers for the 20-server week. Nutanix needs a real
    cluster and a read-only account on it.
11. **Reports first?** Decided: start H1 to H4 at the same time as the
    agent, since they do not depend on it.
12. **When to build the security view.** Decided: at the end of
    this phase, because it needs the package and update lists first.
13. **Who sees vulnerabilities.** Decided: administrators at
    first; they give the permission to others.
14. **When to build media and game servers.** Decided on 2026-12-27: in this phase,
    after the Linux agent, Silo first.

## Notes for later tasks

(Add one line per lesson, newest last.)

- A2: the agent is built for musl and tested on that target, not on the
  developer's own. A dependency with C code needs `musl-tools` in
  `v2-agent.yml`, and ends checking the Windows code from Linux: prefer pure Rust.
- A3: read a frame in the order `parse`, `verify`, agent trusted and number new,
  `read`. The content is unpacked last, so an unknown sender costs little.
- B1: a message is known by its agent, its run and its number, all three;
  `Wait` counts apart, because it is open while the others come and go.
  Anything new that an agent sends goes through `agents/intake.rs`, so that
  the checks stand in one place.
- B2: a new value goes in `sentinel_core::agent::catalog` first; others are
  skipped.
- D1: a graph costs a series for each disk, card and file system. Keep `graph`
  off for what only matters now, such as each core. The percentage of a ZFS pool
  leaves out snapshots and virtual disks; H or D5 can read the pool itself.
- B3: TLS is rustls on Linux and Windows' own on Windows, so the Windows code can
  still be checked from Linux. The installers (C1, C2) write `agent.toml`,
  `install-token` and, on Linux, `machine-uuid`, which only root can read.
- B4: the agent keeps values, not states. From late values D2 makes graphs only: a
  problem that came and went while the server was away is not in the history. If
  that is missed, judge late reports apart and write closed problems.
- D2: a host page shows the checks of an agent like all others. I3 has the tiles.
  Rules by "kind of check" call them `agent`.
- B5: instructions have a time and a size limit in the protocol, and the server
  gives up after it. Stopping a job on the agent comes with the first one that
  takes time (E6); "Check now" takes a moment.
- B6: whether a real server says "on purpose" when it shuts down or restarts has
  to be tried with A1, on Debian or Ubuntu, a Red Hat relative and Windows. Tests
  here only cover the conversation.
- C1: the packages are files beside the web interface (`/agent/`), and
  `sha256.txt` names them. C3 signs them; C4 has to see from there which version
  Sentinel has. `sentinel-agent status` reads `status.json`; what D and E add
  can leave a word there too.
