# Sentinel 2: project plan

Last updated 2026-12-10. Copied from the planning documents; this file is now the source of truth.

## Vision and principles

Sentinel 2 is one self-hosted platform, written in Rust, that monitors every switch, router, firewall, UPS, server, VM, website and service an IT team runs, and tells the right person what broke, why, and what else it took down. It replaces the uptime-only Rust draft (`rewrite/rust`), which sent network monitoring to Checkmk. Network and server monitoring now both live in Sentinel.

**Who it is for:** a small IT team (2 to 10 people) running a few hundred devices and servers over several sites, who want Zabbix's power without its learning curve.

### What it takes from each tool

| Tool | What Sentinel borrows | What it leaves behind |
| --- | --- | --- |
| Zabbix | Seeing everything a device exposes; trigger expressions with time functions (avg, min, max, change, nodata); low-level discovery; **its notification model**: actions with conditions, escalation steps, operations, recovery and update messages, time periods, per-user media and severities | Templates as the way you work; every item thrown at you from the start; the form-heavy config UI and macro syntax |
| LibreNMS | **NetFlow/IPFIX/sFlow traffic analysis**; auto-discovery over LLDP, CDP, ARP and subnet sweeps; OS detection from sysObjectID; per-port graphs out of the box; device overview pages; syslog and trap pages; inventory from ENTITY-MIB | PHP and RRD files; inconsistent page layouts |
| Nagios | **Adding a device in one step and checking what to monitor**; host and service states (OK, WARNING, CRITICAL, UNKNOWN; UP, DOWN, UNREACHABLE); soft and hard states; parent and dependency logic; acknowledgements, comments and scheduled downtime; optional support for its plugins | Text config files and reloads; no built-in graphs |
| Checkmk | Service discovery that shows new and vanished services; folders whose settings inherit down the tree; rules matched by folder, tag and label; the agent and local checks; Business Intelligence (BI) aggregations; the event console for syslog and traps | License tiers; the activate-changes step (Sentinel applies changes live) |
| OpenNMS | Discovery by subnet with detection policies per range (which services to look for); provisioning from outside sources (CSV, NetBox); path outages (a node is unreachable because its path is down); alarm reduction and deduplication with counts; ALEC-style grouping of related alarms into one situation; events that set service state (passive status); event translation and enrichment; scripts and tickets triggered by events; thresholds with re-arm; checks run from several vantage points; flow classification by application; surveillance matrix and availability by category | Java/Karaf stack, XML configuration, a UI that shows its age |

### Principles

1. **Problems first.** Every overview leads with what is wrong now, worst first. When nothing is wrong it says so in one line.
2. **Calm by default, everything on demand.** A device page opens with its health summary and the handful of things that matter. Every other value Sentinel can read sits one click away under **All data**, never thrown at you up front.
3. **Add a device like Nagios.** Type an address, see what the device offers, check what to monitor, save. Device profiles do the work behind the scenes; nobody has to build or edit a template to get started.
4. **Configure once, at the right level.** Settings live on a folder or rule and flow down. A host-level override is visible and easy to undo.
5. **One alert per real problem.** Dependencies, soft states, flap detection and batching stop alert storms.
6. **Every state change has a reason.** Each problem shows the failing value, the threshold, the time and the rule that fired.
7. **Live by default.** Changes take effect without a restart or an "activate" step. Pages update over a live stream.
8. **Dense and fast.** Tables, not card grids. A page with 25,000 ports must stay quick.
9. **Status is never color alone.** Every state also has an icon and a word.
10. **Secure by default.** Least privilege, audit log for every change, secrets encrypted, no work network details in the public repo.
11. **Documented as it is built.** Every feature ships with a how-to article in the built-in, searchable Help wiki and developer notes in the repo, in the same pull request.
12. **Simple by default.** Every feature works with no setup using sensible defaults. Options most people never need sit behind an "Advanced" fold. A new feature has to justify any new page, menu item or required field, and two features that overlap get merged (as Surveillance was merged into Dashboards).
13. **Documented or not done.** Every page has a "?" that opens its Help article. A feature is not finished until its how-to is in Help, written in plain language with screenshots, and the build fails if a page points to a missing article. When a feature changes, its article changes in the same piece of work.

## Decisions and open questions

The owner answered the first seven questions on 9 December 2026 and settled D14 to D20 during the page review on 10 December; those rows are **Confirmed**. Rows marked **Guess** are working assumptions until confirmed.

| # | Question | Answer | State |
| --- | --- | --- | --- |
| D1 | Language and stack | As much Rust as possible: server and agent in Rust (tokio, axum, sqlx). The web UI stays React + TypeScript because it runs in the browser. The database is PostgreSQL 16 + TimescaleDB. Optional Nagios plugins run in whatever language they were written in | Confirmed |
| D2 | Scale target | 500 network devices, 300 servers, 25,000 ports, 10 sites, 20,000 services, \~150,000 metric series at 1 to 5 minute intervals on one 8-core, 32 GB server | Confirmed |
| D3 | Deployment | One main server that everything talks to. Server agents **push** their data so the server does no polling of servers. No remote pollers (removed, 2026-12-10) | Confirmed |
| D4 | Server coverage | Linux and Windows through one Sentinel agent. Nagios plugin support is optional (explained below) | Confirmed |
| D5 | Sign-in and access | **Local accounts are first-class (homelabs too): 14+ characters, breached-password check, MFA on by default (off per account, and for the first one: owner, 2026-12-28) and asked for once, at sign-in (owner, 2026-12-29), lockout. Active Directory (LDAP) sign-in is optional and set up in Integrations, never in first-run setup. Roles limited to sites. Sign in with Microsoft (Entra ID) in phase 2; other OIDC providers later. No separate emergency sign-in (owner, 2026-12-10)** | Confirmed |
| D6 | Look | New design that need not match v1: dark theme by default plus a light theme, follow-the-computer option and a per-user choice; new logo, the watchtower eye (owner, 2026-12-23; replaces the network eye) | Confirmed |
| D7 | Notifications | Zabbix's model: actions with conditions, escalation steps, operations, recovery and update messages, time periods, per-user media with severity filters | Confirmed |
| D8 | Templates | No template-first workflow. Device profiles are applied automatically and stay in the background; you pick checks when adding a device. Editing profiles is an advanced page most users never open | Decided from the owner's answers |
| D9 | NetFlow | NetFlow v5/v9, IPFIX and sFlow collection with LibreNMS-style top talkers ships in v2.0 | Decided from the owner's answers |
| D10 | Database | PostgreSQL + TimescaleDB, not the Rust draft's SQLite: 150,000 series need compression and continuous aggregates | Decided in this plan |
| D11 | Upgrade path | v2 migrates an existing v1 database (devices, ports, sites, monitors, incidents, users, channels, dashboards). Dropped: nothing moves from v1 (owner, 2026-12-28) | Dropped |
| D12 | Repo | Same public repo; v2 was built on a `v2` branch in a Cargo workspace and became `main` on 2026-12-28 (owner), before phase 4 was finished | Confirmed |
| D13 | Config as code | Everything editable in the UI; folders, rules, profiles and alert actions also export and import as YAML | Decided in this plan |
| D14 | Hypervisors | Agentless over each platform's API: Nutanix AHV and Proxmox VE are Must; VMware and Hyper-V Should. All in phase 5 | Confirmed |
| D15 | Racks, patch panels and cables | Rackpath, the owner's documentation tool, owns them. Sentinel doesn't draw racks or cables; a two-way Rackpath connector (phase 7) reads the cable paths and sends live port status back. A CSV patch map is the fallback | Confirmed |
| D16 | Ticketing | Vendor-neutral connector layer (e.g. Zoho Desk). One ticket per problem, routed by host tags (Network to the network admin, Servers to the systems admin, else help desk) through the desk's API, with an email fallback whose subject carries the tags. Zoho Desk, the desk in use today, is the first built-in connector, in phase 2. PRISM (the owner's own ticketing system, still in development) follows when it is in production (phase 8), with its contract in `docs/dev/prism-connector.md` (owner, 2026-12-23) | Confirmed |
| D17 | Alerting for a small team | Default: alerts go to the team, each person with their own media and hours, and the first to acknowledge claims it. On-call rotations stay available but off by default | Confirmed |
| D18 | AI assistants | Sentinel is an MCP server for any AI app the admin allows (Claude, ChatGPT, Copilot, Gemini, local models). Looking and diagnosing are allowed; changes are proposals a person approves; dangerous actions are "Explains only". Phase 6; brought forward by the owner on 2026-12-29 | Confirmed |
| D19 | Who it is for | Small IT teams and homelab users alike: nothing assumes a Windows domain, and first-run setup creates a local admin | Confirmed |
| D20 | Features from other tools | The owner picked from the 15-tool comparison: 41 adds (listed in the feature list), 9 for later, 13 skipped. Config backup, Redfish/IPMI and gNMI moved up from Later | Confirmed |
| D21 | Install options | Docker Compose, ready by the v1 cut-over (phase 4). Linux packages (`.deb`, `.rpm`) with systemd and a setup command for PostgreSQL + TimescaleDB come Later (owner, 2026-12-26). The server runs on Linux only; the agent has its own MSI and Linux packages. A VM appliance is a Later idea (owner, 2026-12-10) | Confirmed |

**What Nagios plugins are.** Small standalone programs, thousands of them free online (`check_disk`, `check_mysql`, `check_snmp`, vendor-specific ones), that each test one thing, print one status line and exit with 0 (OK), 1 (WARNING), 2 (CRITICAL) or 3 (UNKNOWN). Supporting them lets Sentinel watch something it has no built-in check for by dropping in an existing script, run by the agent. Nothing in Sentinel depends on them, so the feature is optional and low priority.

### Still open after the guesses

- [ ] Retention: how long to keep raw metrics (plan: 30 days raw, 1 year 5-minute, 5 years hourly) and raw flows (plan: 7 days raw, 1 year summaries)?
- [ ] Which devices will export NetFlow/sFlow (firewalls, core switches, routers)?
- [ ] Does anything need to reach Sentinel from the internet (public status pages, alert links on phones)? Answered: support running behind a reverse proxy or tunnel (e.g. Nginx Proxy Manager, Cloudflare Tunnel); public pages and the AI remote connector get their own hostnames, and Sentinel is always reached by DNS name over HTTPS.
- [ ] Is there a ticketing system to open tickets in? Answered: desks change, so ticketing is vendor-neutral (D16).
- [ ] Network config backup (Oxidized-style): v2.0 or later? Answered 2026-12-10: v2.0, phase 4, Must.
- [ ] Virtualization: Proxmox, VMware or Hyper-V to poll through their APIs? Answered 2026-12-10: Nutanix AHV and Proxmox VE, both phase 5 Must; VMware and Hyper-V phase 5 Should (tool comparison picks)
- [ ] Nagios Fusion (one view over many servers): the owner picked Add, but Sentinel is one central server. Answered 2026-12-10: dropped (not needed).
- [x] LibreNMS device definitions: LibreNMS is GPL-3.0, so check the license before reusing its definitions. Answered 2026-12-10: the owner OK with doing the license check first.
- [ ] Pending changes: the owner picked Add. Plan: staged review only for big edits, with an optional "review every change" mode, to keep it simple. Confirmed by the owner 2026-12-10.

## Architecture

Sentinel 2 is a Rust Cargo workspace that builds two binaries: `sentinel` (the one main server: API, web UI, collectors, state engine, alerting, flow collector) and `sentinel-agent` (installed on each Linux or Windows server). Everything talks to the one server. Agents do their own collection on the host and **push** results, so the server never polls servers; it only polls network devices over SNMP and runs network checks.

_Architecture diagram: one central Rust server (web/API, pollers, receivers, event engine) with PostgreSQL + TimescaleDB; agents push signed reports to it over HTTPS; no remote pollers._

Collectors, agents and flow exporters feed one ingest pipeline; only the state engine decides what is a problem, and only the alert router talks to people.

### Components

| Component | Rust crate (plan) | Job |
| --- | --- | --- |
| Web UI | React + TypeScript (not Rust) | Single-page app served by the server; live updates over one SSE stream per tab |
| API | `sentinel-api` (axum) | REST under `/api/v2`, one error shape `{error:{code,message,fields?}}`, OpenAPI generated from handlers (utoipa), session cookies and API tokens |
| Config store | `sentinel-config` (sqlx) | Folders, hosts, profiles, rules, users in PostgreSQL; every change versioned (who, when, diff) and applied live |
| Scheduler | `sentinel-sched` (tokio) | Spreads each host's checks over their interval with jitter; per-protocol concurrency limits (SNMP 256, ICMP 64, HTTP 128; tunable) |
| SNMP collector | `sentinel-snmp` on `async-snmp` | v1/v2c/v3 GET, GETBULK, walks, per-device deadlines, one-value-at-a-time fallback for agents that refuse multi-OID GETs |
| Network checks | `sentinel-probes` | ICMP (surge-ping), TCP, HTTP(S) (reqwest/rustls), DNS (hickory), TLS, RDAP, SMTP/IMAP, SSH, LDAP, NTP, push/heartbeat |
| Agent ingest | `sentinel-api` | Agents push over HTTPS every 30 s (configurable) with a token; the server answers with any config change; agents never open a port |
| Flow collector | `sentinel-flow` on `netflow_parser` | NetFlow v5/v9 and IPFIX (UDP 2055/4739), sFlow v5 (UDP 6343, in-house decoder); aggregates per minute before storage |
| Event receiver | `sentinel-events` | Syslog (UDP/TCP/TLS 514) and SNMP traps (UDP 162, decoded with `mib-rs`) |
| Ingest pipeline | `sentinel-ingest` | Batches results into TimescaleDB (COPY, ≤1 s or 5,000 rows); keeps each series' latest value in memory |
| State engine | `sentinel-state` | Pure, I/O-free: values to service states via thresholds and trigger expressions; soft/hard, flapping, stale; host UP/DOWN/UNREACHABLE via parents |
| Problem manager | `sentinel-problems` | Opens, updates and closes problems; acknowledgements, comments, downtime, suppression by dependency |
| Alert router | `sentinel-alert` | Zabbix-style actions: conditions, escalation steps, operations, recovery and update messages; batching, retries, delivery log |
| Discovery | `sentinel-discovery` | Subnet sweeps, LLDP/CDP/ARP crawl, device profile matching, service discovery per host |
| Jobs | `sentinel-jobs` | Reports, backups, retention, BI aggregation, topology refresh |
| Agent | `sentinel-agent` | Linux and Windows collection, local checks, optional Nagios plugins, disk buffer, self-update |

### Key technical choices

- **Rust where it can be.** Server, agent, collectors, flow collector, CLI and migrator are Rust. The UI is TypeScript because browsers run it. PostgreSQL is the one external service.
- **Proven crates, checked.** SNMP: [async-snmp](https://docs.rs/crate/async-snmp/0.18.1) (v1/v2c/v3 with SHA-2 and AES-256, traps and informs, Apache/MIT, pre-1.0). MIB parsing: [mib-rs](https://docs.rs/crate/mib-rs/latest) (SMIv1/v2, pre-1.0). Flows: [netflow\_parser](https://docs.rs/crate/netflow_parser/1.0.3/source/README.md) (v5, v7, v9, IPFIX; 1.0). sFlow has no mature crate, so its decoder is written in-house. Pre-1.0 crates are pinned and wrapped behind our own traits so they can be replaced.
- **One database.** PostgreSQL 16 + TimescaleDB for config, state, events, flows and metrics. Metrics go in one narrow hypertable keyed by `series_id`, compressed after 2 days, with continuous aggregates at 5 minutes, 1 hour and 1 day (created `WITH NO DATA`).
- **No queue or cache service.** tokio channels and in-process caches are enough at the D2 scale.
- **Agents push.** Each agent sends a compact batch every 30 s (gzip JSON; protobuf if it proves too large) and buffers up to 24 h on disk when the server is unreachable.
- **Live config.** A change to a host, profile or rule reaches the affected scheduler tasks and agents within 5 seconds. No "activate changes" step.
- **Secrets encrypted** at rest with a key from `SENTINEL_SECRET_KEY`, generated on first start if absent (fixes issue #16).
- **Rust draft reused.** The pure incident state machine, bounded result writer, error-message rules, agent protocol shape (outbound, `config` + `report`), push monitors, watchdog and first-run setup come from `rewrite/rust`.

### Security design

Sentinel holds a login for every device and can change switch ports, so it is treated as a tier-0 system, like a domain controller. If it were taken over it could damage the whole network, so security is a release requirement, not a feature.

- **Read-only unless you say otherwise.** Monitoring uses read-only logins (SNMPv3 read, read-only API keys). Anything that changes a device needs its own separate write login, is off by default, and is switched on per feature by an admin. One kill switch (a setting and an environment variable) turns every write feature off at once.
- **Safe commands only.** Write actions use fixed command templates, never free text sent to a switch. Ports and VLANs are picked from the inventory and an allowed list; uplinks and trunks are locked; bulk changes have a size limit; changes go to the running config only.
- **Strong sign-in.** AD single sign-on with MFA required for anyone who can change things; local accounts with strict password rules and MFA unless it is turned off for the account, where admin sign-ins notify the other admins; site-scoped roles; a separate "network change" permission; MFA once, at sign-in, never again per action (owner, 2026-12-29); short idle timeouts. Optional two-person approval for shutting ports or moving VLANs.
- **Secrets locked away.** Device logins encrypted with a key kept outside the database (key file or OS keyring, optional HashiCorp Vault or Azure Key Vault). Secrets are never shown back in the UI or API and never logged. Backups are encrypted.
- **Everything audited.** Every sign-in, secret use, setting change and device action goes to an append-only, tamper-evident audit log that can also be forwarded to a SIEM or syslog server.
- **Small attack surface.** The web UI listens only on the management network over HTTPS (TLS 1.2+). Agents connect out to the server over HTTPS and sign every report with their own key, which can be revoked (owner, 2026-12-24; mutual TLS does not pass through a reverse proxy or tunnel); agents open no listening port and run remote commands only if an admin turns that on. Agent updates are signed.
- **Device data is untrusted.** Names, descriptions, syslog and trap text from devices can carry attacks (a switch port named with script code), so everything is escaped in the UI and length-limited. Inbound webhooks need a signed token and are rate limited.
- **Hardened build.** Rust for memory safety; runs as a non-root user with a read-only filesystem and no shell in the image; dependencies pinned and scanned on every build (cargo audit and cargo deny, npm audit); signed releases with a bill of materials.
- **Checked, not assumed.** A threat model kept up to date in the dev docs; a security review at the end of every phase; our own security testing before Sentinel 2 goes into production and again before write features are switched on (phase 4 plan, J6), with an outside penetration test as an option; a way to report vulnerabilities.

## Core object model

Everything Sentinel watches is a **host** with **services**; every service has a **state** and zero or more **metrics**; problems open from states, never directly from raw values. This one model replaces v1's separate monitors, servers, devices, ports, UPS readings and custom metrics.

| Object | Borrowed from | What it is | Example |
| --- | --- | --- | --- |
| Folder | Checkmk | A tree node that holds hosts and carries inherited settings (credentials, contacts, tags, maintenance). The top levels are sites | `Main campus / Server room / Rack A` |
| Site | v1 | A folder flagged as a site, with address, map position, networks, ISPs and circuits | Main campus |
| Host | all | Anything with an address or an agent: switch, router, firewall, AP, UPS, PDU, printer, server, VM, website, external service | `core-sw-01`, `mail.example.org` |
| Host tag and label | Checkmk | Tags are fixed choice groups (Criticality, Role); labels are free `key:value`, many set automatically (`os:ios-xe`, `vendor:cisco`) | `role:core` |
| Device profile | Zabbix template, LibreNMS OS definition | Matched automatically from sysObjectID, sysDescr or the agent's OS. Says what the device can offer (checks, metrics, discovery of ports, disks, PSUs), which of those are **recommended** (checked by default), and sensible thresholds. Users never have to open one; admins can tune them on an advanced page | `Cisco IOS-XE switch`, `Windows Server`, `APC UPS` |
| Detection policy | OpenNMS foreign-source policy | Per subnet or folder: which checks discovery should look for and check (ping, SNMP, HTTP, SSH, RDP, SMB, ...) | "Server VLAN: detect agent, HTTPS, RDP" |
| Service | Nagios, Checkmk | One monitored thing with state OK / WARNING / CRITICAL / UNKNOWN (PENDING before its first check). Chosen by the user when adding a device, or accepted later from service discovery | `Interface Gi1/0/1`, `CPU load`, `Filesystem /var` |
| Metric | Zabbix item | A numeric or text time series. Everything a device exposes can be collected and shown under **All data**, but only chosen services raise problems | `if_in_bps`, `cpu_util` |
| Threshold | Checkmk, OpenNMS | WARN and CRIT levels with time window and re-arm (hysteresis) | CPU > 85 % for 5 min = WARN |
| Trigger | Zabbix | An expression over one or more metrics for cases a threshold can't express | `avg(cpu_util,15m) > 90 and last(load5) > 8` |
| Rule | Checkmk | A setting applied by match (folder, tag, label, name regex) instead of per-host edits | "Uplinks on role:core: CRIT at 90 %" |
| Dependency | Nagios, OpenNMS path outages | Host parents (auto-filled from LLDP/CDP) and service dependencies; a host behind a down parent is UNREACHABLE and silent | Access switch's parent = core switch |
| Problem | Zabbix, Nagios, OpenNMS alarm | An open incident on a host or service with severity, count of repeats, timeline, acknowledgement and comments | `core-sw-01 DOWN since 14:02` |
| Situation | OpenNMS ALEC | Related problems that started together on connected hosts, grouped into one with a likely root | "Building B outage: 1 switch, 14 hosts" |
| Downtime | Nagios | One-off or recurring maintenance on hosts, services, folders or tags | Patch Tuesday 22:00 to 02:00 |
| Action | Zabbix | Conditions + escalation steps + operations (send, run script, open ticket) + recovery and update messages | "P1 network: Teams now, SMS on-call after 10 min" |
| Business service | Checkmk BI, OpenNMS BSM | A tree of hosts and services combined with AND, OR, N-of-M; own state, SLA and status page entry | "Email" |

### Settings precedence

A setting resolves in this order, and the host page shows where each value came from: **host override > rule (most specific match) > folder (nearest first) > device profile default > global default.**

### States and timing (Nagios semantics, kept exactly)

- A non-OK result is **soft** until it repeats `max_attempts` times (default 3, retried every `retry_interval`, default 1 min); only **hard** states open problems and alert.
- Host states: UP, DOWN, UNREACHABLE. Host checks default to ICMP; a host with only an agent uses agent heartbeat.
- **Flapping:** more than 30 % state changes over the last 21 checks marks the service flapping and holds alerts until it settles (both values tunable).
- **Stale:** no data for 3 × the interval sets UNKNOWN with the reason "no data since ...".

## Data model

About 75 tables in nine groups plus one metrics hypertable. All times are `TIMESTAMPTZ`; every config table has `created_at`, `updated_at`, `updated_by` and a row in `config_changes`. Names below are the plan; columns are the important ones, not the full list.

| Group | Tables | Key columns and notes |
| --- | --- | --- |
| Inventory | `folders`, `sites`, `hosts`, `host_tags`, `tag_groups`, `host_labels`, `host_parents`, `host_inventory`, `host_modules` | `hosts`: name, address, alias, folder\_id, check\_mode (ping/agent/none), snmp\_credential\_id, agent\_id, profile\_id, os, vendor, model, serial, sys\_object\_id, enabled, discovered\_at. `host_inventory`: key/value with history. `host_modules`: ENTITY-MIB tree with serials |
| Profiles and rules | `device_profiles`, `profile_checks`, `profile_discovery`, `detection_policies`, `rule_sets`, `rules`, `triggers` | `device_profiles`: match (sysObjectID prefixes, sysDescr regex, agent OS), what it offers, which checks are recommended, default thresholds; shipped as YAML. `rules`: rule\_set, match JSON, value JSON, position |
| Services and metrics | `services`, `series`, `metrics` (hypertable), `metrics_5m`, `metrics_1h`, `metrics_1d`, `text_values` | `services`: host\_id, key (stable, e.g. `if:<ifName>`), name, status (monitored/available/ignored/vanished), interval. Unmonitored metrics can still be collected for **All data**. Port identity uses ifName + MAC, not ifIndex (#39) |
| State and problems | `host_state`, `service_state`, `problems`, `problem_events`, `situations`, `acknowledgements`, `comments`, `downtimes`, `downtime_targets`, `dependencies` | `problems`: host\_id, service\_id?, trigger\_id?, severity, opened\_at, closed\_at, cause, count, situation\_id?, suppressed\_by. One open problem per (host, service, trigger) (#24) |
| Alerting | `actions`, `action_conditions`, `action_steps`, `action_operations`, `media_types`, `user_media`, `time_periods`, `on_call_schedules`, `deliveries` | Zabbix model: action → conditions + steps (from, to, duration) → operations (send to users/groups via media, run script, open ticket); separate recovery and update operations |
| Flows | `flow_exporters`, `flows_1m` (hypertable), `flows_raw` (hypertable, 7 days), `flow_apps` | `flows_1m`: exporter, if\_index, src/dst address and port, protocol, app, bytes, packets, per minute; continuous aggregates by host, app and interface |
| Events and logs | `events` (hypertable: syslog, traps, agent event logs), `event_rules`, `config_backups` | Events kept 30 days raw, compressed after 1 day |
| Topology and visuals | `links`, `fdb_entries`, `arp_entries`, `endpoints`, `maps`, `map_elements`, `dashboards`, `widgets`, `faceplate_layouts`, `business_services`, `bi_nodes`, `status_pages` | Reshaped from v1 `l2`, `sitemap`, dashboards and faceplate tables |
| Platform | `users`, `roles`, `role_scopes`, `sessions`, `api_tokens`, `ldap_servers`, `oidc_providers`, `audit_log`, `config_changes`, `agents`, `credentials`, `settings`, `reports`, `report_runs`, `backups`, `integrations` | `users.`source: local, ad or entra; local accounts follow the local password and MFA rules |

### Retention (defaults, all settings)

| Data | Kept | Size at D2 scale (estimate) |
| --- | --- | --- |
| Raw metrics (1 to 5 min) | 30 days, compressed after 2 days | \~60 GB |
| 5-minute aggregates | 1 year | \~40 GB |
| Hourly aggregates | 5 years | \~15 GB |
| Daily aggregates, problems, audit log | forever | small |
| Syslog, traps, event logs | 30 days | depends on volume; capped by a size setting |
| FDB/ARP history | 30 days | \~5 GB |
| Deliveries, report runs | 90 days | small |

Estimates assume 150,000 series, 8 bytes per compressed point and a 10× compression ratio; they are guesses to check in a load test during phase 1.

## What carries over

Because v2 is Rust, no v1 Go code runs in v2. v1 is the **reference**: its tested behavior, vendor quirks, SQL, OUI table, faceplate drawings and UI components carry over, and each ported module keeps v1's test cases. The React frontend carries over far more directly.

| From | Ported (logic and tests carried to Rust, or code reused) | Rewritten | Dropped |
| --- | --- | --- | --- |
| v1 backend (Go) | SNMP quirk handling (one-value GETs, agent error = reachable); L2 logic (FDB, ARP, LLDP, CDP, Cisco per-VLAN contexts, endpoint placement, OUI table); port roles; site map layout and bundles; faceplate model table; UPS readings; network tools and netguard; backup/restore rules (`--table='public.*'`, single transaction, version check); migration SQL ideas | Monitors, incidents, notifications, agent thresholds, custom metrics (all become services, triggers, problems and actions); metrics store; scheduler | Separate monitor/server/device tables; three-valued `notify_channels` |
| v1 frontend (React) | Design tokens, faceplate drawings, site map canvas, dashboard grid and widgets, MIB browser, Find a device, network tools pages, list filter model | Navigation, overview, host, service and settings pages | Separate SSL page and Status Pages page |
| Rust draft (`rewrite/rust`) | Cargo workspace layout, axum API skeleton, pure incident engine, bounded result writer, error-message rules, agent protocol (`config` + `report`, outbound, 24 h buffer), push monitors, watchdog, first-run setup, one error shape | Storage layer (SQLite to PostgreSQL + TimescaleDB) | Uptime-only scope |

### The 72 review issues

Every issue is either fixed by the new design, fixed in phase 0 on v1 (because v1 stays in production until v2 replaces it), or carried into v2 as a requirement.

| Issues | Topic | Handling |
| --- | --- | --- |
| #11 to #22 | Security | #12, #13, #15, #16, #20 fixed on v1 in phase 0; all twelve are v2 requirements and get a test each |
| #23 to #35 | Monitor and incident correctness | Designed out by the state engine (one open problem per key, downtime handling, paused services close problems, agents raise problems); each becomes a state-engine test case |
| #36 to #45 | Network and Timescale robustness | Retention and compression policies on every hypertable (#26, #36, #43); port identity by name (#39); poll deadlines (#42); counter reset handling (#41); reboot detection persisted (#44); SSE limits (#45) |
| #46 to #61 | Frontend UX | v2 UI ships a shared Modal, toasts, 404 page, one time zone setting, unsaved-change guard, server-side paging and the single design system from day one |
| #62 to #70 | Ops and deploy | Migrations run before serving (#62); generated secrets (#16); non-root pinned images (#65); CI with tests and lint (#66) in phase 0; log rotation; agent self-update (#70) |
| #71 to #82 | Features | All are in the v2 feature list: API tokens, acknowledgement and escalation, dependencies, heartbeats, HTTP assertions, more channels, recurring downtime, audit log page, SSO, Prometheus endpoint, password reset, CSV/JSON export |

## Pages and navigation

Every page has a mockup, and the owner reviewed and locked them all on 2026-12-10. The mockup canvas is the source of truth for layout; this table lists the main routes. Each one has a mockup; the mockup set is linked at the end of this section. A global top bar on every page holds search (hosts, services, IPs, MACs, serials), the open-problem counter, the live connection dot and the user menu.

| Group | Page | Route | Purpose |
| --- | --- | --- | --- |
| Monitor | Overview | `/` | Business-service verdict with hosts and services totals, Active problems, problems in the last 24 h, noisiest checks, availability, planned downtime, recently fixed, then customizable widgets |
| Monitor | Problems | `/problems` | Open and recent problems and situations; filter, bulk acknowledge, schedule downtime |
| Monitor | Problem detail | `/problems/:id` | Cause, value graph around the start, timeline, actions run, dependents suppressed, ack and comments |
| Monitor | Hosts | `/hosts` | Every host in one table; filters by site, folder, tag, state, type; group by site |
| Monitor | Host detail | `/hosts/:id` | Calm summary first; tabs: Overview, Services, Interfaces, Graphs, Inventory, Neighbors, Flows, Events, History, All data, Settings |
| Monitor | Service detail | `/hosts/:id/services/:key` | State, thresholds and where they came from, graphs, state history, check output |
| Monitor | Interface detail | `/hosts/:id/interfaces/:key` | Traffic, errors, utilization, 95th percentile, neighbor, VLANs, flows on this port |
| Monitor | Services | `/services` | Every service across all hosts with saved views |
| Monitor | Downtimes | `/downtimes` | Active and scheduled downtimes, recurring schedules, calendar |
| Traffic | Flows | `/flows` | LibreNMS-style top talkers, applications, conversations, by site, interface or host, any time range |
| Visualize | Network map | `/maps/network` | Auto-built topology of the whole network, layered core → distribution → access, drill into sites |
| Visualize | Maps | `/maps`, `/maps/:id` | Site maps, custom maps, weathermaps, geographic map |
| Visualize | Sites | `/sites`, `/sites/:id` | Site profile: hosts, networks, ISPs and circuits, map, health |
| Visualize | Dashboards | `/dashboards`, `/dashboards/:id` | Grid dashboards and wall display |
| Visualize | Business services | `/business`, `/business/:id` | BI trees with live state, SLA and impact |
| Events | Event console | `/events` | Syslog, traps and agent event logs in one stream |
| Events | Event rules | `/events/rules` | Match, rewrite, count, drop, set state, open or close problems, run a script |
| Reports | Reports | `/reports`, `/reports/:id` | Availability/SLA, traffic and 95th, inventory, problem and alert statistics; schedules and exports |
| Tools | Find a device | `/tools/find` | Search by name, IP, MAC or vendor; where it is plugged in |
| Tools | Network tools | `/tools/net` | Ping, traceroute, DNS, port check, SNMP get/walk, from the server or an agent |
| Tools | MIB browser | `/tools/mibs` | Now "Custom SNMP checks" under Configure: upload a MIB, see what devices answer, turn values into checks; tree browser under Advanced |
| Monitor | Add host (a button on Hosts, no menu item) | `/config/hosts/new` | What do you want to monitor? Then a form for that. A device is Nagios-style: address, detect, check what to monitor, save |
| Configure | Discovery | `/config/discovery` | Subnet scans and schedules, detection policies, results to accept, new-device alerts |
| Configure | Folders and sites | `/config/folders` | Folder tree with inherited settings |
| Configure | Rules | `/config/rules`, `/:set` | Page named "Thresholds and settings": rule sets by topic with matching rules |
| Configure | Tags and labels | `/config/tags` | Tag groups and label rules |
| Configure | Credentials | `/config/credentials` | SNMP, SSH, HTTP, API credentials |
| Monitor | Agents (a tab of Hosts) | `/hosts/agents` | Agent list, versions, install commands, self-update |
| Configure | Device profiles (advanced) | `/config/profiles` | Built-in and custom profiles: what each offers and recommends |
| Configure | Integrations | `/config/integrations` | Alert channels plus data integrations: ticketing (Zoho Desk), Rackpath, NetBox, SIEM, config backup, Grafana, Active Directory, Webex Calling, webhooks, AI assistants (MCP) |
| Alerting | Actions | `/alerting/actions` | Zabbix-style actions: conditions, escalation steps, operations, recovery and update messages |
| Alerting | Users and media | `/alerting/media` | Each person's media (email, SMS, Teams...), severities and active hours |
| Alerting | On-call | `/alerting/oncall` | Optional and off by default: alert groups, day and night, claim and escalate, "Who watches Sentinel?" heartbeat; rotations when switched on |
| Alerting | Channels | `/alerting/channels` | Merged into Configure > Integrations as "Alert channels" (Email, Teams, Webex, SMS, phone call, ntfy...); no separate page |
| Alerting | Delivery log | `/alerting/log` | Every notification sent or failed |
| Admin | Users and roles | `/admin/users` | Users, roles, site scopes; which AD groups or people are synced (Domain Admins blocked by default) |
| Admin | Authentication | `/admin/auth` | Local account rules, Active Directory (optional), Sign in with Microsoft, passkeys, MFA policy |
| Admin | API tokens | `/admin/tokens` | Everyone's tokens with scopes and last use (administrators); one's own are on the profile page |
| Admin | Audit log | `/admin/audit` | Who changed what, with diffs; export to SIEM |
| Admin | Backups | `/admin/backups` | Schedules, download, restore |
| Admin | System health | `/admin/system` | Sentinel's own ingest rate, lag, DB size, flows per second, version |
| Admin | Settings | `/admin/settings` | One page, no tabs: general, time zone, retention, URLs, incoming data ports with allow-lists, look (dark or light), easter eggs switch |
| User | Profile | `/profile` | Password, MFA, media, preferences |
| Public | Sign in, First-run setup, Status page, Public dashboard | `/login`, `/setup`, `/status/:slug`, `/d/:token` | No sidebar |
| Monitor | Surveillance view | /surveillance | Merged into Dashboards: a built-in "Surveillance (TV wall)" dashboard; TV mode works for any dashboard. No separate sidebar item |
| Monitor | Outside services | /outside | "Is it them or us?": vendor status feeds (Microsoft 365, Webex...) next to Sentinel's own checks from each site |
| Traffic | Applications | /flows/apps | How flows are named as applications: your definitions, then device app ID, cloud ranges, then ports |
| Visualize | Status pages | /status-pages | Editor with live preview: look, what to show, who can see it |
| Tools | Guided troubleshoot, Packet capture | /tools/troubleshoot, /tools/capture | An engineer's checks in order until the first failure; captures from a switch, agent, FortiGate or server with decode and pcap download |
| Configure | AI assistants (MCP) | /config/integrations/mcp | Allowed AI apps, local bridge or remote connector, what the AI may do, approvals, AI activity |
| Help | About | /about | Which build this is, whether there is a newer one and what is new in it; report a problem, source code |
| Help | Help wiki | /help, /help/:article | Searchable how-to wiki: built-in articles plus the team's own runbooks; also opens as a side panel from any page |

Mockups: 66 page mockups, grouped by area (Outside services and AI assistants added last), are on the owner's private mockup canvas (ask the owner for access).

## Delivery phases

Ten phases, each ending in a sandbox deploy that the owner signs off before the next starts. No phase is done until its user how-to articles and developer docs are written and searchable in the built-in Help wiki. v1 keeps running in production until phase 4 passes; then v2 replaces it. Sizes are relative (S, M, L, XL), not dates.

_Roadmap: phases 0 to 9; v1 is replaced after phase 4 passes._

Phases 0 to 4 rebuild what v1 already does on the new model; phases 5 to 9 go beyond it.

| Phase | Delivers | Size | Exit criteria |
| --- | --- | --- | --- |
| 0. Groundwork | Cargo workspace on a `v2` branch; CI with tests, clippy and the frontend gate; v1 security fixes #12, #13, #15, #16, #20; UI kit (Modal, Table, Toast, Tabs, forms); crate spikes for async-snmp, mib-rs and netflow\_parser against snmpsim | M | CI green on every PR; v1 patched; each crate reads the v1 snmpsim recordings correctly |
| 1. Core model | Folders, sites, hosts, tags, labels, services, metrics store, scheduler, state engine (soft/hard, flapping, stale), ICMP/TCP/HTTP/DNS/TLS/RDAP/push checks; Hosts, Host, Service pages; local accounts with MFA and first-run setup; dark and light themes; built-in starter tags; Getting started checklist; load test | XL | 300 hosts with 20,000 synthetic services with poll lag under 10 s; state engine passes the #23 to #35 cases |
| 2. Problems and alerting | Problems, situations, ack, comments, downtime, parents and dependencies, Zabbix-style actions with escalation, team alerting without on-call (on-call optional), user media, alert channels, delivery log; Sign in with Microsoft; config snapshots with rollback; Nagios import and side-by-side run; Overview and Problem pages | L | Pulling a core uplink sends exactly one alert listing the suppressed hosts; escalation fires at 10 min unacked |
| 3. Network (SNMP) | SNMP collector; device profiles for every model in the estate; interfaces and graphs; health sensors; ENTITY inventory; faceplates; port roles; Custom SNMP checks; All data tab | XL | Every v1 device reads the same values in v2 side by side for 7 days |
| 4. Discovery, maps, cut-over | Subnet scans and detection policies; Add device with check list; L2 topology; auto network and site maps; parent scan; config backup and compliance; IP address management; latency graphs, VPN tunnels, QoS and IP SLA; AD sign-in; v1 migrator; backups | XL | v1 production database migrates on a copy with zero lost hosts, ports or sites; auto maps match the real core for every site; v2 replaces v1 |
| 5. Servers | Rust agent for Linux and Windows with push, buffering and self-update; server profiles (Linux, Windows Server, Docker, IIS, SQL Server); local checks and Nagios plugins; hypervisors (Nutanix and Proxmox, then VMware and Hyper-V); Redfish hardware health; database checks; waiting OS updates with change tickets; known vulnerabilities per server; incident reports | L | Agent on 20 servers for 7 days within its footprint budget (under 2 % CPU, under 64 MB); 24 h server outage loses no data |
| 6. Flows | NetFlow v5/v9, IPFIX, sFlow collector; minute aggregates; top talkers, applications, conversations; flows on interface and host pages; AI assistants (MCP) and Explain with AI | L | 20,000 flows per second sustained on the D2 server; totals match interface counters within 5 % |
| 7. Events | Syslog and trap receivers, trap decoding, Windows Event Log via agent, event rules, passive status, situations from correlated events; unplanned change detection; Rackpath connector; 802.1X readiness view | M | A link-down trap opens a problem before the next poll |
| 8. Business and reports | Business services, status pages, SLA and traffic reports, scheduled reports, dashboards, audit log page, API tokens UI, exports; ticketing connectors with routing by tags; Webex Calling; change calendar | L | The owner's top three business services show the right state through a planned failover |
| 9. Enterprise | NetBox sync, SIEM export, CVE lookup by OS version, other SSO providers, Prometheus and OpenTelemetry export, optional HA, easter eggs | L | Each integration tested against a real instance |

### Later (v2.1 and after)

UniFi controller; media servers, game servers and media automation ([plan](plans/later-media-and-game-servers.md)); showing where a server runs after a failover ([plan](plans/later-where-a-server-runs.md)); Linux packages for the server (.deb, .rpm); VM appliance image and Proxmox container template; nmap scans and attack surface; mobile push app; predictive thresholds and anomaly detection; and the owner's "add later" picks from the tool comparison: JMX, Modbus and MQTT checks, cloud monitoring (Azure, AWS), streaming export (Kafka), plugin system, Kubernetes, pushing config to many devices, Wi-Fi heat maps.

## Migration, testing and risks

### Migration from v1

Dropped (owner, 2026-12-28): Sentinel 1 is gone and nothing moves from it. It was to be:

- A `sentinel migrate-v1` command reads a v1 database (or a v1 backup file) and writes v2 objects. It runs on a copy first and prints a report of every object mapped, merged or skipped.
- Mapping: uptime monitors → hosts with HTTP/TCP/ping/DNS/TLS services; servers → hosts with an agent; network devices → hosts with the matching template; ports → interface services (keeping roles, descriptions and alert settings); sites and site profiles → site folders; incidents → closed problems; channels → channels plus one alert rule reproducing each monitor's old routing; dashboards, reports, faceplate layouts, site maps → the same objects on new ids.
- Metric history: the last 90 days of 5-minute and hourly data copy into the new aggregates; older raw data is dropped.
- v1 keeps its own agents and server alerts after the cut-over, until phase 5's agent is installed in their place (v1's agent cannot update itself). v2 does not accept v1 agent data.

### Testing

- The state engine and problem manager are pure functions with table tests; each of the issue #23 to #35 cases is a named test.
- Collectors are tested against `deploy/snmpsim` recordings (extended with recordings of every templated vendor, scrubbed of work names and addresses) and recorded HTTP fixtures.
- DB integration tests run in CI against TimescaleDB (`scripts/test-db.sh`), including a migration test from the last v1 schema and a real backup-restore round trip.
- Load test harness: 20,000 synthetic services and 150,000 series, run at full size in each phase from 1 onward. Phases 1 to 4 have no 72-hour run (owner, 2026-12-30): a [three-day watch](dev/load-test.md#still-to-do-the-three-day-watch) during the first production rollout shows whether anything grows over days.
- Frontend: the existing tsc + eslint + vite build gate, plus Playwright smoke tests of each page against a seeded demo database (new in v2).
- Side-by-side: in phase 3 v1 and v2 poll the same devices for 7 days and a script compares values.

### Risks

| Risk | Likelihood | Impact | Mitigation |
| --- | --- | --- | --- |
| Scope is a full Zabbix/OpenNMS-class product; phases slip | High | High | Strict phase exits; "Later" list absorbs anything new; v1 stays in production until phase 4 |
| Rust rewrite loses v1's tested network behavior | Medium | High | Port each v1 test case with its module; snmpsim recordings for every quirk; 7-day side-by-side in phase 3 |
| Key Rust crates are pre-1.0 (async-snmp, mib-rs) | Medium | Medium | Pin versions, wrap behind our own traits, spike them in phase 0, contribute fixes upstream |
| TimescaleDB size or query speed at 150k series plus flows | Medium | High | Load test in phase 1 and again in phase 6; flows stored as minute aggregates, raw flows kept 7 days |
| Vendor quirks (Tripp Lite GETs, Cisco VLAN contexts, UniFi PoE) | High | Medium | Reuse v1's documented handling |
| Windows agent adds a second platform | Medium | Medium | Same Rust code base cross-compiled; MSI built and signed in CI |
| Name clash: OpenNMS ships a component called "Sentinel" (its telemetry processor) | Low | Low | Keep the name; avoid OpenNMS terms in docs |
| Public repo leaks work details through recordings or docs | Medium | High | Scrub step in the recording tool; pre-commit check for private address ranges and known hostnames |
