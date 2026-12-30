# Sentinel 2: feature list

Last updated 2026-12-26. Copied from the planning documents; this file is now the source of truth.

Every feature Sentinel 2 will have, with where the idea comes from, the phase it ships in (see the project plan) and its priority. Source codes: **Z** Zabbix, **L** LibreNMS, **N** Nagios, **C** Checkmk, O OpenNMS, **v1** current Sentinel, **new** none of these. Priority: **Must** for v2.0, **Should** for v2.0 if time allows, **Later** for v2.1+.

### Changes from the review (2026-12-09 to 12-10)

- **Removed:** remote pollers (one central server; a WAN outage raises one "Site unreachable" problem). Break-glass / emergency sign-in (local accounts are normal accounts with strict rules). Separate Media types page (now Alert channels in Integrations). Settings tabs. AD in first-run setup.
- **Added, phase 1-2:** built-in starter tags, agent approval and revoke, lightweight Rust agent, dark and light themes, local-first setup, local account security rules, Sign in with Microsoft (phase 2), incoming data ports with allow-lists, Nagios import and side-by-side run.
- **Added, phase 3-5:** team alerting without on-call, "Who watches Sentinel?" heartbeat, Outside services, status page editor, hypervisors (Nutanix and Proxmox).
- **Added, phase 6-9:** AI assistants (MCP server), 802.1X readiness view, Rackpath connector (racks, patch panels and cables live in Rackpath, not Sentinel), ticket routing by tags (Zoho Desk API, email fallback), easter eggs. Plus 41 adds from the tool comparison (table below); config backup, Redfish/IPMI and gNMI moved up from Later.
- **Changed:** on-call rotations off by default; AD sync only for chosen groups or people (Domain Admins blocked); YAML import is "Import profile" with a preview; Rules page renamed Thresholds and settings; the agent is Rust, not Go.

### Added from the tool comparison (the owner's picks, 2026-12-10)

Each row joins its section when the build plan for that phase is written. Phases and priorities are my first guess.

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Hover mini-graphs | Hover any port, sensor or device in a list to see its last 24 hours; one shared component | Observium | 1 | Must |
| Getting started checklist | Home card on a new install: add devices, set alerts, invite the team, each step linked to its Help article; hides when done | Nagios XI | 1 | Must |
| Experimental features switch | Admin can turn on preview features; off by default | Nagios XI | 1 | Should |
| LibreNMS device definitions | Use LibreNMS's device definitions as a starting point for device profiles. LibreNMS is GPL-3.0, so a license check comes first | LibreNMS | 1 | Should |
| Parent scan | Traceroute from the server fills in each host's parent automatically; results go to a review list | Checkmk | 4 | Must |
| Config snapshots with rollback | Every change to Sentinel's own settings is saved; restore an earlier snapshot in one click (audit) | Nagios XI | 2 | Must |
| Pending changes | Big edits (bulk, imports, rule changes) are staged, shown as a diff, then activated together. Optional "review every change" mode, off by default, to keep it simple | Checkmk | 2 | Should |
| API access off by default | No role can use the API until it is granted | Zabbix | 2 | Must |
| Forecast thresholds | "Disk full in N days" style thresholds (time left), on by default for disks | Zabbix | 3 | Must |
| Relative-change thresholds | Alert on a % change from the last poll or the usual level, with re-arm; catches a dead link that sits inside fixed limits | OpenNMS | 3 | Must |
| Redundancy groups | A site counts as cut off only when all its uplinks are down; one WAN link down is a warning. Works with Site unreachable | Icinga | 3 | Must |
| Deadpool | Hosts down for N days (default 30) move to a "Retired?" list and are removed after someone confirms | Nagios XI | 3 | Should |
| Per-user landing page | Each user or role picks the page or dashboard they land on after sign-in | Zabbix | 3 | Should |
| Smokeping-style latency graphs | Spread of ping times, loss and jitter over time per target and WAN link | LibreNMS | 4 | Must |
| VPN tunnel status | Each site-to-site tunnel up or down, with traffic; firewall interfaces | SolarWinds | 4 | Must |
| IP address management | Subnet use from discovery scans, DHCP scope nearly full alerts (Windows DHCP via agent, network gear via SNMP), IP conflicts, DNS records that don't match | SolarWinds | 4 | Must |
| NetPath to outside services | Hop-by-hop path from each site to Microsoft 365, Webex and the ISPs, with latency and loss per hop and history; feeds Outside services "them or us" | SolarWinds | 4 | Should |
| QoS class graphs | Traffic and drops per QoS class (Cisco CBQoS) | Observium | 4 | Should |
| Cisco IP SLA results | Read latency and jitter probes the routers already run | Observium | 4 | Should |
| Certificate sweep | Scan subnets for TLS certificates on switches, printers, iLOs and appliances; expiry and weak keys | Icinga | 4 | Should |
| Hardware health (Redfish) | iDRAC and iLO: fans, power supplies, temperatures, RAID, even when the OS is down (moved up from Later). Hardware with IPMI only: Later (owner, 2026-12-24) | Zabbix | 5 | Must |
| Database checks | SQL Server, MySQL/MariaDB, PostgreSQL: connections, locks, backup age, replication; as agent checks. Oracle: Later, a Nagios plugin until then (owner, 2026-12-24) | Zabbix | 5 | Must |
| HTTP/JSON value checks | Pull a number out of any REST or JSON API (JSONPath or regex), built in the UI, no plugin | Zabbix | 3 | Should |
| NAS and SAN storage | Synology, NetApp and similar over SNMP or API: health, capacity, latency | SolarWinds | 5 | Should |
| Agentless Windows (WinRM) | For Windows boxes that can't run the agent; off by default. Moved to Later by the owner, 2026-12-24: those are watched with ping, ports and SNMP | OpenNMS | Later | Later |
| Live per-second view | "Live" switch on a host page streams one-second CPU, disk and traffic from the agent for 10 minutes, then stops | Netdata | 5 | Should |
| Missing checks | Hosts missing obvious checks: server without a disk check, switch without uplink alerts, no parent, no owner tag | PRTG | 5 | Should |
| Time-limited share link | Read-only link to a dashboard or problem for someone without an account; expires (1 hour to 7 days); audited. Problems and reports in phase 5, dashboards in phase 8 | Checkmk | 5, 8 | Should |
| Outage heatmap widget | Sites or categories by how much downtime they had | OpenNMS | 8 | Should |
| Explain with AI | Button on a problem: likely cause from the evidence and suggested fix steps, optionally in alerts too. Uses the AI the admin allows (same settings as AI assistants); off by default; device text treated as untrusted | Checkmk, Auvik | 6 | Should |
| Flows by country | Where traffic goes by country and ASN; alert on unexpected countries | Auvik | 6 | Should |
| Log explorer | Browse and search the systemd journal and Windows event logs the agent collects, from the host page | Netdata | 7 | Should |
| AI config change summary | Plain-words summary of what a config diff changed. Rollback is "Explains only": the steps are shown and a person applies them | Auvik | 7 | Should |
| Workflow builder | Visual if-then flows on top of event automation (if down: ping, restart service, open ticket) with a test mode | ManageEngine | 8 | Should |
| In-browser SSH and web tunnel | Open a device's CLI or web page from Sentinel. Off by default, separate role, every session recorded in the audit log | Auvik | 8 | Should |
| Load balancer pools | F5 and NetScaler pools, members and virtual servers | Observium | 8 | Should |
| Streaming telemetry (gNMI) | For devices that support it; SNMP stays the default (moved up from Later) | OpenNMS | 8 | Should |
| OpenTelemetry metrics export | Next to the Prometheus export | Icinga | 9 | Should |
| Similar-metric detection | Finds hosts that behave alike and flags the odd one out | PRTG | 9 | Should |
| Metric correlations | Pick a spike and see which other metrics changed most at that moment | Netdata | 9 | Should |
| BGP Monitoring Protocol (BMP) | Route change history from routers that send BMP | OpenNMS | 9 | Should |

**Later (the owner: add later):** JMX, Modbus and MQTT checks; cloud monitoring (Azure, AWS); anomaly baselines; streaming export to Kafka and similar; native mobile app with push; plugin system for custom pages; Kubernetes; pushing config changes to many devices; Wi-Fi heat maps on floor plans. Post-incident write-ups are already covered by the Incident report.

**Skipped:** OpenTelemetry traces and APM, bandwidth billing, PeeringDB, usage statistics, MPLS and carrier features, RMON, desktop endpoint agent, Prometheus scraping, PromQL, SCIM, deep packet inspection (ntopng), NetBox racks and cables (Rackpath covers them).

## 1. Hosts, folders, templates, rules and discovery

### Hosts and inventory

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| One host model | Switches, routers, firewalls, APs, UPSes, PDUs, printers, servers, VMs, websites and external services are all hosts | N, C | 1 | Must |
| Host check mode | ICMP (default), agent heartbeat, TCP port, or none (service-only hosts such as a website) | N | 1 | Must |
| Multiple addresses | Primary address plus extra IPv4/IPv6 addresses and DNS name; checks pick which to use | Z | 1 | Must |
| Auto-detected facts | Vendor, model, OS and version, serial, sysObjectID, sysLocation, sysContact, uptime, last reboot | L | 3 | Must |
| Hardware inventory | ENTITY-MIB tree: chassis, modules, PSUs, fans, SFPs with serials and part numbers; agent: CPU, RAM, disks, NICs, BIOS | L, C | 3, 5 | Must |
| Software inventory | Installed packages and Windows programs from the agent, with change history. Must since 2026-12-24: known vulnerabilities need it | C | 5 | Must |
| Inventory history | Every change to an inventory field is kept with a timestamp ("firmware 17.6.4 → 17.9.3 on 2 Nov") | C | 3 | Must |
| Custom fields | Admin-defined fields (asset tag, owner, warranty end, purchase date, notes) with warranty-expiry service | Z | 3 | Should |
| Host notes and links | Markdown notes and external links (vendor portal, runbook, Checkmk/NetBox page) on each host | v1 | 1 | Must |
| Device web page link | Click a device's address to open its own web page in a new browser tab, straight from the person's computer (never through Sentinel). Link format set by folder, rule or host (`web.link`); phase 3 discovery shows it only when the device answers on a web port | Owner | 1 | Must |
| Enable, disable, pause | Disable stops checks; pause keeps the host but closes its problems and marks it paused (fixes #30) | v1 | 1 | Must |
| Bulk edit | Change folder, tags, credentials or template for many hosts at once with a preview | C | 1 | Must |
| Bulk import | CSV import and export of hosts with a dry run (v1 BulkUpload extended) | v1 | 4 | Must |
| Clone host | New host from an existing one's settings | Z | 1 | Should |

### Folders, sites, tags and labels

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Folder tree | Unlimited depth; drag hosts and folders between them | C | 1 | Must |
| Inherited folder settings | Credentials, check interval, contact groups, tags, alert rules scope, maintenance; overridable lower down, with a "set here / inherited from" marker | C | 1 | Must |
| Sites | A folder flagged as a site: address, coordinates, time zone, networks, ISPs, circuits, notes (v1 site profiles) | v1 | 1 | Must |
| Tag groups | Admin-defined choice groups (Criticality, Role, Environment, Network segment) usable in every rule | C | 1 | Must |
| Built-in starter tags | Ships with 7 ready groups: Role, Criticality, Environment (production, DR, test, lab), Site, Category, Owner team, Patch group. Role, Category, Site and Environment are filled in automatically from detection and folders; unsure guesses go to a "Needs a look" list. Each group shows what it drives (default checks, severity, paging, dashboards, maps, reports, patch downtimes). Built-ins can be renamed, extended or hidden but not deleted; "Reset built-ins to defaults". Your own groups sit alongside. | owner (2026-12-10) | 1 | Must |
| Labels | Free `key:value` pairs set by hand, by discovery (`os:`, `vendor:`, `model:`) or by label rules | C | 1 | Must |
| Host groups | Named groups for permissions and reports, defined by folder, tag, label or hand-picked | Z | 1 | Must |

### Device profiles (templates kept in the background)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Automatic profiles | A profile is matched from sysObjectID, sysDescr or the agent's OS; the user never picks or edits one to get started | L, new | 3 | Must |
| Offers and recommends | Each profile lists everything the device can be checked for and checks the recommended few (e.g. switch: ping, uptime, CPU, memory, PSUs, fans, uplinks; not every access port) | new | 3 | Must |
| Everything visible on demand | Every value the profile can read is collected at a low rate and shown on the host's **All data** tab; anything there can be promoted to a monitored service in one click | Z | 3 | Must |
| Shipped profiles | Generic MIB-2, interfaces, Cisco IOS/IOS-XE/NX-OS, Ubiquiti EdgeSwitch and UniFi, FortiGate, HP/Aruba, APC/Eaton/Tripp Lite UPS, printers, Linux, Windows Server, Docker, IIS, SQL Server, HTTPS website, DNS, mail | Z, L | 3, 5 | Must |
| Profile editor (advanced) | Change what a profile recommends and its default thresholds; test against a live host; most users never open it | Z | 3 | Should |
| Custom profiles | Clone a profile or build one from Custom SNMP check picks for unsupported devices | Z, v1 | 3 | Must |
| YAML import and export | Profiles, rules, folders and actions round-trip as YAML for git. Buttons say "Import profile" / "Export" (no YAML jargon). Every import opens a preview first: safety check (read only, no commands or scripts, file valid), which devices it would match now and any clash, what it collects and its thresholds; then Cancel, Import as hidden (test first) or Import. Imported profiles can only read, never write to devices | Z | 3 | Must |

### Thresholds and settings (rules)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Rule sets by topic | Thresholds per check type, check intervals, retries, credentials, agent plugins, service discovery parameters, interface filters, notification periods | C | 1 | Must |
| Match conditions | Folder (with or without subfolders), tags, labels, host name regex, service name regex, host group | C | 1 | Must |
| Rule evaluation | Per rule set: first match wins, or all matches merge (per-parameter first match) | C | 1 | Must |
| Rule explain | On any host or service: which rules matched, which one won, and the effective value | C | 1 | Must |
| Rule search | Find every rule touching a host, a service or a parameter | C | 1 | Should |
| Disabled and expiring rules | Disable a rule or give it an end date (temporary threshold raise) | new | 1 | Should |

### Discovery

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Add device (Nagios-style) | Type an address or name → Sentinel detects what it is → a checklist of everything it offers with the recommended items checked → uncheck or check more → choose site and contacts → save. Under a minute per device | N, new | 4 | Must |
| Add several | A tab on Add device: paste names or IPs (one per line) or drop a CSV. Each is detected, then grouped by profile so you pick what to monitor once per group (e.g. all 20 access switches), with per-host overrides before saving | owner, N | 1 | Must |
| Subnet scanning | Sweep CIDRs and ranges (with exclusions) by ICMP, ARP and SNMP with a credential list; on demand or scheduled (e.g. nightly) | L, O, Z | 4 | Must |
| Detection policies | Per subnet or folder: which services to probe for (SNMP, agent, HTTP/HTTPS, SSH, RDP, SMB, DNS, SMTP, printers on 9100) and which to check | O | 4 | Must |
| Neighbor crawl | Follow LLDP, CDP and ARP from known devices to find new ones, limited to allowed subnets | L, O | 4 | Must |
| Device identification | sysObjectID and sysDescr pick vendor, model, OS and profile; reverse DNS and NetBIOS names; MAC vendor from OUI | L | 3, 4 | Must |
| Discovery inbox | New devices proposed with type, site (from subnet-to-site mapping) and profile; accept one, accept all, ignore, or always auto-add | Z, C | 4 | Must |
| Auto-add rules | Add discovered devices automatically when they match (subnet, vendor, sysName pattern), using the profile's recommended checks | Z, O | 4 | Should |
| New-device alert | A MAC or IP never seen before on a monitored network raises an informational problem (rogue device watch) | new | 6 | Should |
| Service discovery | Per host: new, vanished and unchanged services; accept, ignore with a reason; periodic rediscovery every 4 h with a "services changed" notice | C | 3 | Must |
| Interface filters | Rules for which ports become monitored services; default monitors uplinks and server ports, collects the rest without alerting | L, C | 3 | Must |
| Import from sources | CSV, NetBox, DNS zone; re-sync keeps Sentinel in step (OpenNMS requisitions) | O | 9 | Should |
| Bulk add | Accept a whole scan, or a CSV, with per-row review | v1 | 4 | Must |

## 2. Data collection

### Active checks (from the server)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| ICMP | Packet loss, RTT min/avg/max, jitter; unprivileged sockets or CAP\_NET\_RAW with a clear error | N, v1 | 1 | Must |
| TCP | Connect time; optional send/expect strings and TLS | N | 1 | Must |
| HTTP(S) | Method, headers, body, auth, status ranges, keyword present/absent, JSON path assertions, response-time WARN/CRIT, redirects, client certs (#75) | N, v1 | 1 | Must |
| TLS certificate | Days to expiry, chain validity, hostname match, weak protocol and cipher flags; reported on HTTPS checks and standalone | v1 | 1 | Must |
| Domain expiry | RDAP with WHOIS fallback; interval at least 12 h; lookup failure = UNKNOWN, never CRIT | v1 | 1 | Must |
| DNS | Record types A, AAAA, CNAME, MX, TXT, NS, SOA, PTR, SRV; expected values; resolver choice; SOA serial drift between servers | N | 1 | Must |
| Push / heartbeat | Unique URL per service; down if no ping within interval + grace; ping can carry status, message and a value (#74) | v1, new | 1 | Must |
| Mail | SMTP banner and STARTTLS, IMAP/POP login, optional round-trip send and receive | N | 1 | Should |
| SSH | Banner and optional login test | N | 1 | Should |
| LDAP / AD | Bind and search response time | N | 1 | Should |
| NTP | Offset and stratum against a server | N | 1 | Should |
| RADIUS | Access-Request with a test account | N | 9 | Later |
| SNMP get | Single OID as a quick service without a template | v1 | 3 | Must |
| Nagios plugins | Run any `check_*` plugin on an agent you choose, which may be on the machine that hosts Sentinel (the server's own image cannot start programs), with arguments, macros and perfdata parsing | N | 5 | Must |
| Synthetic web flows | Multi-step browser checks (log in, click, assert) with Playwright | new | Later | Later |

### SNMP and network

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| SNMP v1, v2c, v3 | authNoPriv/authPriv with SHA-2 and AES-256; credential lists tried in order; context support | v1 | 3 | Must |
| Fast polling | GETBULK walks, per-device concurrency cap, per-poll deadlines (#42), `GetEach` fallback for agents that refuse multi-OID GETs | v1 | 3 | Must |
| Interfaces | In/out bps, packets, unicast/multicast/broadcast, errors, discards, utilization %, admin/oper status, speed, duplex, VLANs, alias; 64-bit counters with wrap and reset handling (#41) | L | 3 | Must |
| Interface identity | Keyed by ifName + MAC, not ifIndex, so renumbering keeps history and settings (#39) | new | 3 | Must |
| Port roles | Uplink, network link, WAN, access, server, AP, phone, unused; set automatically from LLDP/CDP and routes, or by hand (v1 portroles) | v1 | 3 | Must |
| Interface thresholds | Utilization, errors per second, discards, status change, speed or duplex change; per role by rule | C | 3 | Must |
| 95th percentile and totals | Per port and per group of ports, monthly | L, v1 | 3 | Must |
| Device health | CPU, memory, temperature, fans, PSUs, storage, stack members, module status, optics DOM (Tx/Rx power, temp) | L | 3 | Must |
| Reboot detection | sysUpTime decrease raises a warning; persisted across restarts (#44) | L, v1 | 3 | Must |
| Routing | BGP peers state and prefixes, OSPF neighbors, routing table size | L | 6 | Should |
| Wireless | AP clients, channel, utilization (UniFi controller and SNMP) | L | Later | Later |
| UPS and power | Battery charge, runtime, load, input/output voltage, on battery, self-test result, PDU outlet load (v1 upsmon) | v1 | 3 | Must |
| PoE | Per-port PoE draw and budget per switch | L | 3 | Should |
| Printers | Toner and drum levels, page count, paper jam and door states | L | 3 | Should |
| MIB library | Custom SNMP checks (Configure): add a vendor MIB (dependencies resolved), pick a model or device, Sentinel walks them and lists the values they actually answer with live readings and recommended ones checked; check what to monitor with thresholds; saved into the device profile so new devices of that model get it; "try on one device first". The MIB's traps listed with a choice each (problem, close problem, history), saved as event rules. Full tree browser with Get/Walk under Advanced (OpenNMS-style upload plus SolarWinds-style browse; the owner 2026-12-09). | v1 | 3 | Must |
| Faceplates | Realistic and simple front-panel drawings with live port state (v1) | v1 | 3 | Must |
| UniFi controller | Devices, ports, PoE, clients through the controller API | v1 roadmap | Later | Should |
| Config backup | Pull running config over SSH, store versions, diff, alert on change (moved into 2.0 from Later by the owner's comparison picks; detail under Config backup and compliance) | L (Oxidized) | 4 | Must |
| NetFlow / sFlow / IPFIX | Top talkers, protocols, conversations per interface | v1 roadmap | Later | Later |

### Server agent (Linux and Windows)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| One agent binary | Rust, built for Linux amd64/arm64 and Windows amd64; systemd service and Windows service (MSI) | v1, C | 5 | Must |
| Outbound only | Agent pushes to the one server over HTTPS every 30 s with a per-agent token; no listening port | v1, Rust draft | 5 | Must |
| Agent trust: approval and revoke | A valid one-use install token is trusted automatically. Anything else (expired token, a host that already has an agent, a cloned VM) goes to a "Waiting for approval" list, and nothing it sends is stored until approved. Revoke on every agent blocks its key at once, refuses its data and is audit-logged | owner (2026-12-10) | 1 | Must |
| Lightweight Rust agent | Single Rust program (target \~10 MB, no runtime to install) for Windows and Linux. Footprint budget enforced by the agent itself: target under 2% CPU and 64 MB memory, low process priority, heavy checks wait while the host is busy, offline buffer capped (200 MB). Agents page shows each agent's own CPU and memory plus fleet averages. Numbers are design targets, to be proven in phase 1 load tests | owner (2026-12-10) | 1 | Must |
| Enrollment | Install command or MSI with server URL and one-time token; host created or matched automatically | v1 | 5 | Must |
| Buffering | Disk-backed buffer up to 24 h when the server is unreachable (#70) | Rust draft | 5 | Must |
| Self-update | Server offers a newer version; agent verifies signature and swaps itself (#70) | new | 5 | Must |
| System metrics | CPU (per core, steal, iowait), load, memory, swap, disks (space, inodes, IO, latency), network, processes, uptime, logged-in users | all | 5 | Must |
| Service discovery on host | Filesystems, NICs, systemd units / Windows services set to auto, Docker containers, listening ports | C | 5 | Must |
| Windows specifics | Event Log channels with filters, performance counters, pending reboot, Windows Update status, IIS sites, SQL Server, AD replication, DHCP and DNS roles | Z, C | 5 | Must |
| Linux specifics | Package updates pending, kernel reboot needed, journald units failed, RAID (mdadm), SMART, NTP sync | C | 5 | Must |
| Waiting updates on every main Linux family | apt, dnf, zypper (SUSE, openSUSE) and pacman (Arch), security updates apart, restart needed. Owner request, 2026-12-24 | owner | 5 | Must |
| Change tickets for OS updates | One ticket per patch group and window, 3 days ahead, with each server and its updates; approval in the help desk turns the window into planned downtime; afterward the ticket says who was updated, needs a restart or failed. Sentinel never installs. Owner request, 2026-12-23, approved 2026-12-24 | owner | 5 | Must |
| Known vulnerabilities per server | The agent sends its package list; the server matches it with the distributions' and Microsoft's own security data, marks what CISA lists as exploited, and shows the update that fixes it. Nothing about the servers leaves Sentinel. Own permission, administrators only at first. Same database as Firmware and vulnerability watch. Owner request, 2026-12-24 | owner | 5 | Must |
| Basic security settings per server | Firewall off, system out of support, risky services open to the network, SMBv1, SSH root password sign-in, antivirus off. Read only | owner, new | 5 | Should |
| Docker | Containers up/down, restarts, CPU and memory per container, image age | v1 | 5 | Must |
| Hypervisors: Nutanix and Proxmox | Agentless, from the Sentinel server over HTTPS with a read-only API account (no agent inside the hypervisor). Nutanix AHV: Prism Central v4 REST API, no Prism Element fallback since Nutanix is retiring its older APIs; clusters, hosts, VMs, storage containers, CVM health, cluster resiliency (can it survive a node loss), data protection/replication, Prism alerts pulled in as events. Proxmox VE: REST API with an API token (PVEAuditor role); cluster quorum, nodes, VMs and LXC containers, storage pools, ZFS/Ceph health, backup job results, HA state, pending updates. Both: each VM is matched to its agent host (by name, UUID or MAC) so a VM shows its hypervisor and node, VM placement history, CPU ready/overcommit, and "which VMs go down if this host fails" feeds the map and business services. Add a cluster once and pick what to watch (Nagios-style). VMware vCenter/ESXi (hosts, VMs, datastores, snapshots) and Hyper-V use the same adapter (the owner's comparison picks: Should). VMs show up as hosts from hypervisor data even without an agent. API field names to be confirmed in phase 0 | owner (2026-12-10), Z, L | 5 (Nutanix, Proxmox Must; VMware, Hyper-V Should) | Must |
| Add VMs from the hypervisor | Connect a Proxmox or Nutanix cluster once and Sentinel lists every VM and container with suggested checks; pick the ones you want and add them all at once. New VMs appear as "found, add it?", with an option to add them automatically (into a chosen folder, with tags from the hypervisor). A VM shut down on purpose or deleted is flagged for review, not reported as an outage. Owner request, 2026-12-23 | owner | 5 | Must |
| Media servers | Silo, Jellyfin, Emby, Plex, Audiobookshelf and Navidrome, read from the Sentinel server with a key: who is watching, library totals, space, tasks, errors, version; what each one reports differs. Owner request, 2026-12-27 | owner | Later | Later |
| Media automation | Sonarr, Radarr, Prowlarr and Seerr, read with a key: the problems they report, queue, missing titles, failing indexers, requests waiting. Owner request, 2026-12-27, to be added later | owner | Later | Later |
| Game servers | Steam's server query, without a Steam key: up or down, map, players over time. Owner request, 2026-12-27 | owner | Later | Later |
| Process checks | Count, CPU and memory for a named process | N | 5 | Must |
| Log file watch | Pattern match in text logs with WARN/CRIT and context lines | Z, C | 5 | Should |
| Local checks | Script prints `0 "Name" metric=1 Text`; each line becomes a service | C | 5 | Must |
| Nagios plugins on agent | Run `check_*` plugins locally with timeouts | N | 5 | Must |
| Agent remote tools | Ping, traceroute, port check run from the agent (v1 tools S1) | v1 | 5 | Must |
| Least privilege | Runs as its own user on Linux; no Docker socket unless the Docker check is enabled (#17) | new | 5 | Must |
| Agentless SSH | Basic Linux metrics over SSH for hosts that can't run the agent | Z | Later | Later |

### Events (syslog, traps, event logs)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Syslog receiver | UDP 514, TCP and TLS; RFC 3164 and 5424; matched to hosts by source address | L, C | 7 | Must |
| SNMP trap receiver | v1, v2c, v3 traps and informs; decoded with the MIB library | L, Z | 7 | Must |
| Agent event logs | Windows Event Log and journald entries shipped by the agent | C | 7 | Must |
| Event console rules | Match on host, facility, severity, text regex; actions: drop, rewrite, set state, count N in M minutes, open a problem, close a problem on a matching event, expire after X | C | 7 | Must |
| Event rule safety | Rules are built from known messages with a plain-words summary (regex under Advanced). Test any rule against the last 7 or 30 days of real events before saving (what it would match and which problems it would open). New rules can run in dry run for N days (log only, alert no one). Health checks flag rules that never match, rules hidden behind an earlier rule, noisy rules and events no rule matched. "Why did or didn't this alert?" traces one event through every rule. Every save is a version with one-click rollback. A final safety-net rule keeps everything else as history so nothing is silently lost. Built-in rule packs ship with sample events and expected results that run as automated tests. | owner | 7 | Must |
| Event search | Fast full-text search with time range, host and severity filters | L | 7 | Must |
| Event-driven problems | Link-down trap opens the interface problem before the next poll; the next poll confirms or clears it | new | 7 | Must |

### Flows (NetFlow, IPFIX, sFlow)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Flow collector | NetFlow v5 and v9, IPFIX, sFlow v5 on configurable UDP ports; template caching; exporters matched to hosts and interfaces | L, O | 6 | Must |
| Top talkers | Top sources, destinations, conversations, ports, protocols and applications for any time range | L | 6 | Must |
| Views by scope | Whole network, site, exporter, interface (in and out), host ("who does this server talk to?") | L, O | 6 | Must |
| Application classification | Port/protocol/subnet rules name traffic (HTTPS, SMB, backups, Teams); custom rules | O | 6 | Must |
| Flow drill-down | From an interface graph spike, click the time to see the flows behind it | L | 6 | Must |
| Name resolution | Addresses shown with host names from Sentinel, DNS and endpoint names | L | 6 | Must |
| Flow thresholds | Alert when an application or host exceeds a rate (e.g. backups over the WAN during the day) | O | 6 | Should |
| Retention | Raw flows 7 days, minute aggregates 90 days, hourly 2 years (settings) | new | 6 | Must |
| Sampling awareness | Scales sampled flows by the exporter's sampling rate | L | 6 | Must |

## 3. States, triggers, problems and downtime

### States, thresholds and triggers

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Service states | OK, WARNING, CRITICAL, UNKNOWN, PENDING; host states UP, DOWN, UNREACHABLE | N | 1 | Must |
| Soft and hard states | `max_attempts` and `retry_interval` per rule; only hard states open problems | N | 1 | Must |
| Thresholds | WARN and CRIT upper and lower levels; absolute, percentage or rate; optional "for N minutes" | C | 1 | Must |
| Predictive levels | Levels from the same hour of previous weeks (e.g. CRIT at 3× usual traffic) | C | Later | Later |
| Trigger expressions | `last`, `avg`, `min`, `max`, `sum`, `count`, `change`, `diff`, `nodata`, `percentile`, `trendline` over a time window; and/or across metrics and hosts | Z | 1 | Must |
| Recovery expressions | Separate condition to close (hysteresis), e.g. open above 90 %, close below 80 % | Z | 1 | Must |
| Expression tester | Evaluate a trigger against the last 7 days and show when it would have fired | new | 1 | Must |
| Severity | Information, Warning, Average, High, Disaster; CRIT maps to High by default, settable per rule | Z | 1 | Must |
| Flap detection | Over 30 % state changes in the last 21 checks marks flapping; alerts held; both settable | N | 1 | Must |
| Stale detection | No data for 3× interval → UNKNOWN "no data since" | C | 1 | Must |
| Check output | Every state carries a human message ("connection refused", "HTTP 503", "94 % used, CRIT at 90 %") | Rust draft | 1 | Must |
| Check now | Re-run any service or host check immediately from the UI | N | 1 | Must |

### Problems

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| One open problem per cause | Unique per host, service and trigger; a restart never duplicates or re-alerts (#24) | Rust draft | 2 | Must |
| Problem timeline | Opened, value changes, severity changes, notifications sent or failed, acks, comments, escalations, closed | v1, Z | 2 | Must |
| Acknowledge | With a comment; sticky (until OK) or until the next state change; optional "stop escalation" | N | 2 | Must |
| Unacknowledge | Return a problem to unacknowledged | Z | 2 | Must |
| Comments | On problems, hosts and services, with author and time | N | 2 | Must |
| Manual close | Close a problem whose trigger allows it (e.g. event-driven problems) | Z | 2 | Must |
| Change severity | Raise or lower a problem's severity with a reason | Z | 2 | Should |
| Suppress | Hide a problem until a time without downtime | Z | 2 | Should |
| Root cause and symptoms | Dependents grouped under the root problem; one alert for the root | Z, N | 2 | Must |
| Problem duration and downtime | Duration, time to acknowledge, time to resolve; counts toward SLA except in downtime | v1 | 2 | Must |
| Bulk actions | Acknowledge, comment, downtime, close for many problems | N | 2 | Must |
| Ticket link | Field for an external ticket number with link | new | 2 | Should |
| Unplanned change detection | A config change (syslog, config backup diff, agent: software installed, service changed) outside any downtime or change window opens an "Unplanned change" event with who, when and the diff; can be routed like any problem | owner | 7 | Should |
| Change calendar | Calendar of planned windows (downtime, change tickets pulled from the service desk) next to detected changes, by site; click through to the diff and the problems that followed | owner | 8 | Should |
| Retention | Problems kept forever; their events kept with them | v1 | 2 | Must |

### Correlation (from OpenNMS)

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Alarm reduction | Repeats of the same problem increase a counter and update "last seen" instead of opening new problems | O | 2 | Must |
| Path outages | When a host's path to Sentinel is down, it is UNREACHABLE and silent; the path is computed from topology, not only hand-set parents | O | 6 | Must |
| Redundancy and failover watch | You mark which paths are primary and which are backup (WAN links, uplinks, default routes, firewall and router pairs). Sentinel watches routing next-hops and default routes, BGP/OSPF neighbors, HSRP/VRRP active router, LACP members, firewall HA role and traceroute paths from Sentinel to key targets. When traffic moves to a backup path it opens a "Running on backup path: redundancy lost" problem, even though nothing is down, and clears it when traffic fails back. A redundancy view lists each pair as Primary active, On backup or Degraded. | owner | 3 (routes, neighbors, HA), 4 (paths on map) | Must |
| Situations | Problems that start within a short window on connected hosts are grouped into one situation with a likely root; one notification for the whole situation | O (ALEC) | 7 | Should |
| Passive status | An event (trap, syslog, webhook) can set a service's state for devices that can't be polled | O | 7 | Must |
| Event-triggered automation | Run a script or webhook when a problem or event matches (restart a service, open a ticket) with an audit trail | O, Z | 7 | Should |

### Downtime and dependencies

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Scheduled downtime | On hosts, services, folders, tags or host groups; start, end, reason, author | N | 2 | Must |
| Recurring downtime | Daily, weekly, monthly by weekday ("2nd Tuesday 22:00 to 02:00") in a chosen time zone (#77) | Z | 2 | Must |
| Flexible downtime | Starts when the problem starts within a window, lasts N minutes | N | 2 | Should |
| Downtime behavior | Checks run and data is kept; no alerts; problems opened during downtime are marked and excluded from SLA; a problem still open when downtime ends alerts then (#23) | N, Rust draft | 2 | Must |
| Downtime calendar | Calendar view of past and upcoming downtime | new | 2 | Should |
| Host parents | Manual or auto-filled from LLDP/CDP links and the server's own path; a host whose parents are all DOWN is UNREACHABLE and stays quiet | N | 2, 6 | Must |
| Service dependencies | "If service A is CRIT, don't alert for B" (e.g. WAN circuit → remote site hosts) (#73) | N | 2 | Must |
| Agent-down dependency | Services from an agent go UNKNOWN, not CRIT, when the agent itself is down | C | 5 | Must |
| Site unreachable | When a site's WAN link or router is down, its hosts go UNREACHABLE and one "Site unreachable" problem is raised instead of one per host; agents there buffer and catch up afterward | Z | 8 | Must |

## 4. Alerting, contacts and on-call

Built on Zabbix's notification model, which the owner named as the one to copy.

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Actions | Each action has conditions (severity, site, folder, host group, tag, host, service name, problem name, time period, acknowledged or not, in downtime or not) combined with and/or or a custom formula | Z | 2 | Must |
| Operations | Send to users or user groups via chosen media; run a script on the server or an agent; open or update a ticket | Z | 2 | Must |
| Zoho Desk ticketing | Built-in connector for Zoho Desk, the desk in use today (Zoho Desk API with OAuth): a problem opens one ticket, routed to a department and assignee from the host's tags; updates and recovery go on the same ticket, and the ticket closes with a report when the problem resolves (High and Disaster wait until a person says what fixed it); a quick return reopens it; assign, comment and close in Zoho Desk come back to Sentinel within minutes, without a webhook. First connector on the vendor-neutral layer (owner, 2026-12-23: swapped with PRISM) | Owner | 2 | Must |
| PRISM ticketing | Built-in connector for PRISM (the owner's own ticketing system, still in development): same behavior as the Zoho Desk connector, on the same connector layer. Contract: `docs/dev/prism-connector.md`. Moved from phase 2 when Zoho Desk took its place (owner, 2026-12-23) | Owner | 8 | Must |
| Escalation steps | Steps with from/to and a step duration ("step 1 at 0 min to the network group, step 2 at 15 min to the on-call phone, steps 3 to 5 every 30 min to the IT manager"); stop when acknowledged | Z | 2 | Must |
| Recovery operations | Separate message and recipients when the problem resolves, with outage duration | Z | 2 | Must |
| Update operations | Notify when someone acknowledges, comments, changes severity or closes a problem | Z | 2 | Must |
| Pause for downtime and for symptoms | Escalation pauses during downtime and for problems suppressed by a dependency or grouped in a situation | Z, O | 2 | Must |
| User media | Each user has their own media (email, SMS number, Teams, ntfy topic) with a severity filter and "when active" hours per media entry (UI always says "media", never "medium") | Z | 2 | Must |
| User groups | Network team, server team, management; actions and permissions target groups | Z | 2 | Must |
| Alert channels | Email (SMTP), SMS (Twilio, Telnyx, Plivo or email-to-SMS), Microsoft Teams, Webex messaging (bot in a space; reply "ack" to acknowledge), phone call / voice (press 1 to acknowledge; for escalation when critical is not acknowledged), Slack, Discord, SIGNL4, ntfy, Pushover, Gotify, PagerDuty, Apprise (for Telegram, Matrix, Signal and 100 more), webhook with JSON template, script (#76). Channels live in Configure > Integrations under "Alerting: how messages reach people" (the separate Media types page is gone; clicking a channel opens its setup and message template), so all outside systems are in one place | Z, v1 | 2 | Must |
| Message templates | Per media type and per event (problem, recovery, update) with macros ({HOST.NAME}, {EVENT.SEVERITY}, {ITEM.VALUE}, {EVENT.DURATION}, ack link) and live preview | Z | 2 | Must |
| Time periods | Named periods (business hours, after hours, holidays) used in conditions and media | Z, N | 2 | Must |
| On-call rotations | Weekly or daily rotations with handover time and overrides; an "on-call" virtual user that resolves to whoever is on duty. OFF by default (small teams alert groups instead); when on: swap requests the other person accepts, Monday "you're on call" message with open problems, Outlook calendar feed | new | 2 | Should |
| Team alerting without on-call (default) | Out of the box: one "IT team" group plus smaller groups; business hours (with a holiday calendar) vs. night/weekend split, day alerts to the shared Teams/Webex channel, night only high and critical to phones; first to acknowledge claims the problem and the others get "\<name> is on it"; no claim in 30 min escalates (SMS group, then call the IT Director). "Who's on what" list on the On-call page | owner (2026-12-10) | 3 | Must |
| Who watches Sentinel (heartbeat) | Sentinel sends a heartbeat every minute to an outside check (any healthchecks-style service, or a second small box); 5 minutes of silence texts the IT team. Status and Send test on the On-call page and System health | Claude (2026-12-10) | 3 | Must |
| Batching and storm guard | Collect events per channel for N seconds (default 10) into one digest; over X alerts in Y minutes collapses into a summary | Rust draft, new | 2 | Must |
| Ack from the message | Signed one-click acknowledge link in email, Teams and Slack | new | 2 | Should |
| Delivery log | Every send with action, step, channel, recipient, outcome and error; 3 retries with backoff | Z, v1 | 2 | Must |
| Test and replay | Test a channel; replay an action against a past problem to see who would have been told and when | new | 2 | Must |
| Alerts-off hosts | Checked, counted for SLA, acts as a parent, never notifies | Rust draft | 2 | Must |
| Self-monitoring alert | Watchdog pings an external dead-man's switch so Sentinel going down is noticed | Rust draft | 2 | Must |

## 5. Topology, maps, dashboards and business services

### Topology and maps

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Built-in network map | Auto-drawn from LLDP, CDP, FDB and routing data; no drawing needed. Layered layout: internet/WAN at top, then core, distribution, access, with servers and APs folded into counts per switch | L, O, v1 | 4 | Must |
| Drill-down | Geographic map → site → network closet or rack → device faceplate → port, each a click | new | 4 | Must |
| Live state on the map | Devices colored and labeled by state; links colored by utilization with in/out rates; a down link drawn broken | L, v1 | 4 | Must |
| Map layout guarantees | Boxes and labels never overlap: the layout engine checks every box and link label for collisions before drawing and moves or groups items until none overlap. Tiers by role (internet, edge, core, distribution, access) with one lane per site; links drawn as right-angle elbows so they never cross boxes; LAGs drawn as one link with a count; names that are too long are shortened with the full name on hover. A group bigger than the set limit collapses into a "+ N more" box. Positions stay stable between refreshes, new devices take a free slot in their lane, and pinned positions are kept. Whole-network view shows one box per site at large scale, and you drill in for detail. Built with an automated layout test that renders 1, 10 and 100 sites (up to 500 devices) and fails on any overlap. | owner | 4 | Must |
| Bundles and LAGs | Parallel cables drawn as one bundle with member count and partial-down state (v1) | v1 | 4 | Must |
| Path view | Pick two hosts and see the L2/L3 path between them highlighted, with each hop's load | new | 6 | Should |
| Map editing | Drag to tidy, pin positions, add hand-drawn links and notes; auto layout keeps your pins | v1, Z | 4 | Must |
| Change detection | New, moved or vanished links and devices highlighted since a chosen date | new | 6 | Should |
| L2 tables | FDB (Q-BRIDGE, dot1d, Cisco per-VLAN contexts), ARP, LLDP, CDP every 5 minutes; kept 30 days | v1 | 4 | Must |
| Endpoint placement | Each MAC placed on an edge port, behind an AP, behind a link port, or ARP-only; vendor from OUI; user names | v1 | 4 | Must |
| Find a device | Search name, IP, MAC (any notation) or vendor; answer "switch X port Y, VLAN Z, last seen" with history | v1, L | 4 | Must |
| Find a device: who, where, act | Search also by user name, serial, phone extension, wall jack, last 4 of a MAC, or a pasted list. Shows who is signed in (AD sign-in events, DHCP, 802.1X), wireless AP, SSID and signal, the wall jack, patch panel and room from Rackpath (or an imported patch map CSV), live port health (speed, errors, PoE, traffic) and 30–90 days of history with user. Port actions for network admins: bounce, shut, cycle PoE, change access VLAN; confirm, show the command, audit log; uplinks and trunks locked. Off by default (owner, 2026-12-09): an admin turns it on and adds a separate write login (SNMPv3 write or SSH); changes go to the running config only, never saved to startup. | owner | 4 (search, jacks), 7 (sign-ins), 8 (port actions) | Should |
| 802.1X readiness view | Before an 802.1X rollout: per site, switch and port, shows whether the switch model and firmware support it, what is plugged in (PC, phone, printer, camera, AP; from LLDP, MAC vendor, DHCP and sign-in data), which devices can do 802.1X and which will need MAB or an exception list, and phones behind PCs. Exportable plan per site; during rollout tracks ports moved to 802.1X and auth failures. Feeds Find a device once 802.1X is live | owner (2026-12-10) | 7 | Should |
| Custom maps | Free canvas with hosts, business services, links, text, images and nested maps, live states | Z | 6 | Should |
| Weathermaps | Links colored by utilization with in/out labels over a background image | L | 6 | Should |
| Geographic map | Sites on an OpenStreetMap map, colored by worst state | L, O | 4 | Must |
| Export | PNG, SVG and Visio-compatible export of any map | new | 6 | Should |
| TV mode for any dashboard and public links | Fullscreen with auto-rotate; read-only links without addresses (v1) | v1 | 4 | Must |

### Dashboards

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Own Overview pages | People put together their own Overview from boxes: drag, resize, share, 12 looks each for hosts and services, problems, sites, outside services, downtime, saved graphs, clock, notes. Moved up by the owner, 2026-12-30 | new | Built | Must |
| Grid editor | Drag, resize, per-user and shared dashboards (v1 phase 4) | v1 | 9 | Must |
| Widgets | Problems list, host/service state grid, graph (any metrics, stacked, overlay), single value, gauge, top N (ports, CPU, disk), map, site map, faceplate, BI state, SLA, clock, text, iframe, event stream, on-call | v1, Z | 9 | Must |
| Dashboard variables | A dashboard filtered by a site, folder or host picker (Grafana-style) | new | 9 | Should |
| Host dashboards | Each template ships a default host overview layout | Z | 3 | Must |
| Graph builder | Ad-hoc graph of any metrics across hosts, saved as a graph or sent to a dashboard | Z | 3 | Must |
| Graph features | Zoom by drag, time-range presets, compare to previous period, show problems and downtime as bands, export PNG/CSV | L, Z | 3 | Must |
| Grafana | Read-only data source endpoint so Grafana can chart Sentinel metrics | new | Later | Later |

### Business services and status pages

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| BI aggregations | Tree of hosts, services and other business services with AND (worst), OR (best), N of M, and "ignore in downtime" | C | 9 | Must |
| BI rules by pattern | A node can pick children by tag or regex ("all services named `IIS*` on hosts tagged `role:web`") | C | 9 | Should |
| Impact view | From any host, which business services it feeds | C | 9 | Must |
| BI alerts | A business service can open its own problem and alert (for management contacts) | C | 9 | Must |
| SLA | Target per business service or host; availability per month with downtime excluded | v1 | 9 | Must |
| Status pages | Public or internal pages from business services; manual incident posts and scheduled maintenance notices; never reveals addresses | v1, Rust draft | 9 | Must |
| Outside services ("is it them or us?") | Monitor > Outside services. Down-detector style view of cloud services and internet links we depend on, checked two ways: (1) the vendor's own status feed (Microsoft 365 tenant Service health via Graph service communications API; Webex Status API; standard Statuspage-style JSON or RSS for others) and (2) Sentinel's own checks to the service from every site and both internet links. Verdict Them / Us / All good; banner explains it in words. When it's them: related problems linked and marked "Likely outside", one alert instead of many, ready text for status page and help desk. Built-in catalog (Microsoft 365, Webex, Zoom, Google, Zoho, AWS, Azure, Cloudflare, GitHub, Okta...) plus any status page link. Optional paid crowd reports (Downdetector Pro, IsDown) as a third signal | owner (2026-12-10) | 4 | Should |
| Status page editor | Visualize > Status pages, several pages (e.g. Public, Staff internal) with a live preview and Publish. Look: title, logo, light/dark/follow visitor, accent color, top message, own web address, time zone. What it shows: pick business services, rename them for the audience, group them; toggles for uptime bars (period), uptime %, current incidents, planned maintenance, past incidents (period), response time chart. Access: anyone, internal network only, or password. Subscribe by email, RSS, Teams/Webex. Incident posts are drafted from the problem and posted by a person, never automatic. Never shows host names or addresses | owner (2026-12-10) | 8 | Should |

## 6. Reports and tools

### Reports

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Availability / SLA | Per host, service, host group, site or business service; downtime excluded; against target | v1, N | 9 | Must |
| Metric reports | Ports, port roles, devices, sites: 95th percentile, totals, peaks, previous-period comparison (v1 phase 5) | v1 | 9 | Must |
| Capacity | Disks and links forecast to full (linear trend), top growth | Z | 9 | Should |
| Problem statistics | Most frequent problems, MTTA, MTTR, by team and severity | Z | 9 | Must |
| Incident report (one incident) | One click from any problem or situation: outage length, detect / acknowledge / resolve times, who and which business services were affected, SLA effect, traffic chart, a timeline built from Sentinel's own record plus engineers' notes and quick actions, who was told and when, linked tickets. Summary, root cause and follow-up actions are editable text; facts and times are locked. Draft then final; export PDF or Word, email, or share a read-only link. Branded. | owner | 5 | Must |
| Incident summary (period) | Every incident in a month or quarter for leadership: count by severity and site, total outage time, MTTA and MTTR trend, top causes, open follow-up actions, links to each incident report. Scheduled delivery. | owner | 5 | Must |
| Alert statistics | Alerts sent per channel, per person, after-hours load | new | 9 | Should |
| Inventory reports | Hardware and software by model, firmware, serial, warranty end; free/used ports per switch | L | 9 | Must |
| Schedules | Daily, weekly, monthly by email; shared links (v1) | v1 | 9 | Must |
| Export | PDF, CSV, JSON for every report and for problems, deliveries, hosts and ports (#82) | v1 | 9 | Must |

### Tools

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Network tools | Ping, MTR-style traceroute, DNS lookup, port check, run from the server, an agent or a switch (ping and traceroute sourced from a chosen VLAN), streamed live (v1 S1) | v1 | 4 | Must |
| Guided troubleshoot | Enter who or what is affected (user, device, IP, MAC, jack) and what they can't reach. Sentinel runs an engineer's checks in order: find the device, port health, gateway, every link on the path, DNS, the app port through firewalls, recent changes on the path, app server health. Shows the first failing check as the answer with evidence and links (unplanned change, config diff, incident report). | owner | 6 | Should |
| Packet capture | Capture where the problem is: a switch port (Cisco on-box Embedded Packet Capture over SSH), a server through its agent (libpcap / Npcap), a FortiGate (its packet sniffer), or the Sentinel server. Capture filter, time and size caps. Read it in the browser: packet list, protocol detail, display filters and Follow TCP stream, decoded by tshark (the Wireshark engine, run as a separate program). A "What stands out" summary (retransmissions, resets, zero windows, DNS and TLS errors). Download .pcap for Wireshark. Needs the packet capture permission; auto-delete after 7 days; audited. | owner | 8 | Should |
| More engineer tools | Path analysis (every switch, port and link between two points, L2 and L3); DHCP test (discover and offer); TCP and TLS check (certificate chain, expiry, protocols); HTTP timing (DNS, connect, TLS, first byte); live port view (1-second traffic and errors); read-only show commands from an allowed list (show interface, mac address-table, logging, spanning-tree, cdp neighbors) with parsed output; config diff between backups; bandwidth test (iperf3 between agents or to the server); voice quality test (UDP jitter, loss and MOS between agents, for Webex readiness); subnet calculator; IP usage per subnet with conflicts; MAC vendor and whois / ASN lookup; Wake-on-LAN. | owner | 4–8 | Should |
| Internet speed test | Measures an internet line's real download and upload speed and latency, by a button on the circuit or on a schedule. Off by default; a schedule allows a few runs a day at most, since each run fills the line for several seconds and moves a gigabyte or more. Results are graphed on the circuit page next to the speed entered there, with a warning when the line stays well under it. Runs from the Sentinel server for the server's own line, or from an agent at a site for that site's line. To settle in the phase plan: which test service (its terms of use must allow automated tests; a self-hosted test server is an option), and that a result can never be faster than the testing machine's own network connection, so the page says which machine ran it. Sits next to the iperf3 bandwidth test in More engineer tools | owner (2026-12-25) | 5 | Should |
| SNMP tools | Get, walk, bulkwalk against any host with its credentials, results decoded with MIBs | L | 3 | Must |
| Host quick actions | From a host: ping, traceroute, SSH/RDP/HTTPS links, open in vendor UI | L | 1 | Must |
| Run history | Every tool run kept with output, author and target (v1 toolruns) | v1 | 4 | Must |
| Guard rails | Admin-only or granted permission, rate-limited, audited, target allowlist (v1 netguard, #20) | v1 | 4 | Must |
| nmap scans | Profiles, results, history and diff (v1 roadmap S2, S3) | v1 roadmap | Later | Later |
| Packet capture | Bounded capture on an agent, .pcap download (v1 roadmap S6) | v1 roadmap | Later | Later |

## 7. Users, security, API and operations

### Users and access

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Active Directory sign-in | LDAPS bind and search, AD groups mapped to roles and site scopes, nested groups, nightly sync, disabled AD accounts locked out within 15 minutes (#79). Only members of mapped groups (or individually added people) are synced and can sign in, never the whole domain. Each mapping sets role, sites and alert group. Built-in admin groups (Domain Admins, Enterprise Admins) are blocked by default; recommended setup is dedicated groups (Sentinel-Admins, -Network, -Servers, -Viewers) | Z, C | 4 | Must |
| Local accounts: security rules | Local accounts are a normal option (no separate "emergency login" link; local and AD users share one sign-in box) and keep working if AD is down. Enforced rules: 14+ character password checked against known-breached passwords, no reuse of last 5; second step (authenticator app or passkey) on by default, can be turned off per account, off for the first one (owner, 2026-12-28); lockout after 5 failures; optional source-network limit; admin sign-ins notify other admins; all audited | new | 4 | Must |
| Roles | Admin, Operator (ack, comment, downtime, check now, tools; no config), Viewer, plus custom roles from permissions | Z, C | 1 | Must |
| Site scopes | A role can be limited to sites or folders; the user sees only those hosts, problems, maps, flows and reports | Z, C | 1 | Must |
| MFA | TOTP and passkeys; enforceable per role (#11) | v1 | 1 | Must |
| OIDC SSO | Entra ID, Google, Authentik, Keycloak. "Sign in with Microsoft" (Entra ID) button on the sign-in page, shown only when configured; brings the organization's Microsoft MFA and Conditional Access; roles from Entra groups like AD. Microsoft sign-in pulled forward to phase 2 at the owner's request (2026-12-10); other providers stay later | new | 2 (Microsoft), 9 (others) | Should |
| SAML | For organizations that require it | new | Later | Later |
| Local accounts | Argon2id, password policy, lockout; for small installs without AD | v1 | 1 | Must |
| Local-first setup (homelab ready) | First-run setup never asks for Active Directory: 1 create local admin (password only; a second step can be added later), 2 server basics, 3 first devices, 4 alerts; steps 2-4 skippable. Local accounts are a full first-class option for homelabs and small sites. AD is connected later in Configure > Integrations; the first local admin stays a normal local account. Sign-in page has one box for local and AD accounts, plus "Sign in with a passkey"; "Sign in with Microsoft" appears only when it is set up | owner (2026-12-10) | 1 | Must |
| Invitations and reset | Email invitations (atomic, #19) and self-service reset for local accounts (#81) | v1 | 1 | Must |
| Sessions | HttpOnly cookie, 30-day sliding; revoked on demotion, delete, password change or AD disable (#15) | Rust draft | 1 | Must |
| User preferences | Time zone, date format, start page, density, media and mutes; all actually applied (#47) | v1 | 1 | Must |
| Dark and light themes | Dark by default, Light, or follow the computer; system default in Settings > Look, each person can override on Your profile; TV mode always dark. Optional color-blind safe status (shapes as well as colors). All colors come from theme tokens so both themes stay in step | owner (2026-12-10) | 1 | Must |
| Incoming data ports with allow-lists | Settings lists every port Sentinel listens on (443 web/API/agents, 162 traps, 514/6514 syslog, 2055/4739 NetFlow/IPFIX, 6343 sFlow), each with on/off, allowed source networks, and last-hour volume; anything from an unlisted address is dropped and counted on System health | Claude (2026-12-10) | 2 | Must |
| Easter eggs | Small hidden jokes in the UI. All approved by the owner: (1) ping 127.0.0.1 → "There's no place like 127.0.0.1"; (2) search "it's always DNS" → real DNS check, "It was DNS" / "It wasn't DNS. Mark the calendar"; (3) all green 30 days → banner "Nothing's broken. Suspicious."; (4) Problems at zero → "Inbox zero. Go touch grass."; (5) 1,000 days uptime → "Old faithful" badge + "...maybe patch it?"; (6) Konami code → "night watch" look with packets moving on map links; (7) rotating loading messages throughout the app (the owner's favorite; starter set of \~30, admins can add their own); (8) 404 → "This page is in a maintenance window"; (9) 100th acknowledged problem → one-time "Centurion" toast; (10) hidden Help article "How to explain to leadership that it wasn't the network"; (11) the eye on the sign-in page reads along as you type your username, shuts for your password, peeks when you show it, turns red when it is wrong, dozes off after a minute, minds being poked, and rushes past you when you are in (built early, phase 2; has its own switch, apart from Jokes). Built 2026-12-29: 1, 3 (whenever all is OK, not after 30 days), 4, 5 (as text), 6 (the tower and its light, without packets on the map), 7 (30 lines; admins cannot add their own yet), 8, 10, and new: a line beside page titles, special days, empty lists, words in the search box, poking the eye in the logo. Still open: 9, and 2 only answers without a real DNS check. Rules: one switch in Settings to turn them all off (per user and system-wide); in alerts only one line after the facts, with a switch of its own that is off at first, and never on a Disaster (owner, 2026-12-28); never in reports, tickets, TV mode, the public status page or the audit log; never a fake problem or a changed number; text and small visuals only, no sounds, no outside downloads; each one listed in a hidden Help article | owner (2026-12-10) | 9 | Could |

### Security

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Secrets encrypted | Credentials and channel secrets encrypted with a generated key (#16) | v1 | 0, 1 | Must |
| Credentials of one's own | SSH sign-ins under Your profile that only their owner sees and uses, for ping and traceroute from a device and for one copy of a configuration (owner, 2026-12-28) | C | 4 | Should |
| Audit log | Every config change, login, ack, tool run and export with actor, IP and diff; page in Admin (#78) | v1, Z | 1 | Must |
| Rate limiting | Login and API rate limits; trusted proxy list instead of trusting X-Forwarded-For (#13) | new | 0, 1 | Must |
| CSRF and headers | Origin check, JSON-only mutations, CSP, HSTS when HTTPS | Rust draft | 1 | Must |
| TLS | Built-in Let's Encrypt or supplied certificate; agents pin a self-signed CA (#64) | new | 1 | Must |
| Security policy | SECURITY.md and private vulnerability reporting (#22) | new | 0 | Must |

### API and integrations

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| REST API | Everything the UI does, under `/api/v2`, with an OpenAPI document and a built-in API explorer | Z | 1 | Must |
| API tokens | Per user, with scopes (read, write, admin), expiry and last-used (#71) | v1 | 1 | Must |
| Webhooks out | Problem and change events to any URL | new | 2 | Must |
| Prometheus | `/metrics` for Sentinel's own health; optional export of selected series (#80) | new | 9 | Should |
| Config as code | YAML export and import of folders, templates, rules, alert rules | C | 3 | Must |
| CLI | `sentinel` CLI for import, export, migrate, restore, user reset | new | 4 | Must |
| Nagios import and side-by-side run | Import a Nagios configuration (hosts, host groups, services, check commands and plugins, contacts, time periods, dependencies). Each item is mapped to a Sentinel profile, check or Nagios-plugin check; a review screen shows what mapped cleanly, what needs a decision and what didn't carry over, before anything is saved. Then a side-by-side mode runs both for a set period and lists every disagreement (Nagios alerted, Sentinel didn't, or the reverse) so Nagios can be retired with confidence | owner (2026-12-10) | 2 | Must |

### Operations

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Install | Docker Compose with pinned images, non-root containers, generated secrets, migrations before serving (#62, #65) | v1 | 0 | Must |
| Linux packages | `.deb` and `.rpm` for the server with a systemd service, its own non-root user and hardening (read-only paths, no new privileges); a setup command installs PostgreSQL 16 and TimescaleDB from their official repositories or points at an existing database; upgrades through the package manager, migrations before serving; signed packages and a signed apt/dnf repository; for x86-64 and ARM, tested on Debian 12 and 13, Ubuntu 24.04 and 26.04, RHEL 9 and 10 ([supported by TimescaleDB](https://www.tigerdata.com/docs/get-started/timescaledb-supported-platforms)). Moved to Later by the owner, 2026-12-26: Docker Compose is enough for now | new | Later | Later |
| VM appliance | Ready-made VM image (Nutanix, Proxmox, VMware) and a Proxmox container template | new | later | Could |
| Upgrades | In-app "update available" notice and changelog; schema version checks | new | 4 | Must |
| Backups | Nightly config backup and full backup with metrics option; download; restore with version check and real restore test (v1 rules) | v1 | 4 | Must |
| System health page | Poll lag, queue depths, collector errors, DB size and growth, cache hit, agents online, license-free version info | Z, C | 1 | Must |
| Self-monitoring | Sentinel monitors itself as a host with services ("poll lag", "DB size", "ingest rate") | Z | 1 | Must |
| Remote pollers (removed) | Removed (owner, 2026-12-10): one central server only, agents push to it. Not planned | Z | — | Removed |
| Logs | Structured JSON logs with rotation (#67); log level per component at runtime | new | 0 | Must |
| High availability | Active/passive server with shared Postgres | Z | Later | Later |

## 8. UI-wide behavior

These apply to every page and are checked in every page review.

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Global search | Top bar finds hosts, services, IPs, MACs, serials, folders, templates and pages; keyboard shortcut `/` | L, new | 1 | Must |
| Command palette | `Ctrl K`: jump to any page or run an action (ack, check now, add host) | new | 1 | Should |
| Live updates | One SSE stream per tab; tables update in place without losing scroll or selection; pauses in hidden tabs (#57) | v1 | 1 | Must |
| Server-side tables | Paging, sort, filter and column choice on the server for every list; no "first 50 only" (#51) | new | 1 | Must |
| Saved views | Any filtered table saved as a named view, personal or shared, pinned to the sidebar | C | 1 | Must |
| Filters in the URL | Every filter and tab lives in the address so links are shareable (v1 monitoring list) | v1 | 1 | Must |
| State badges | Icon + word + color for every state; never color alone | Rust draft | 1 | Must |
| One time zone | All times in the user's chosen zone with hover for UTC and relative ("12 min ago") (#48) | new | 1 | Must |
| Shared components | One Modal (focus trap, Escape, no lost input), one Toast system (announced, stays on error), one button set, one input set (#46, #55, #59) | new | 0 | Must |
| Unsaved-change guard | Leaving a form with edits asks in-page; no `window.confirm` (#56) | v1 | 1 | Must |
| Errors | Show the server's reason; distinct "not found" vs "couldn't load, retry" (#53, #54); a real 404 page (#49) | new | 1 | Must |
| Loading and empty states | Skeletons while loading; first-run guidance when empty (#50) | new | 1 | Must |
| Accessibility | Labeled inputs, keyboard reachable rows, visible focus, WCAG AA contrast (#60) | new | 1 | Must |
| Mobile | Every page usable on a phone: tables become two-line cards, problem ack in two taps | v1 | 1 | Must |
| Density | Comfortable and compact table density per user | C | 1 | Should |
| Context links | Every host, service, problem, interface and site name is a link; breadcrumbs on detail pages | new | 1 | Must |
| Keyboard | `a` acknowledge, `d` downtime, `c` comment, `j`/`k` move in lists | new | 2 | Should |

## 9. Enterprise features

What separates a homelab monitor from one an organization can run its network on. Most come from OpenNMS, Zabbix and commercial tools (SolarWinds, PRTG).

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Directory and least privilege | Local and AD sign-in, Sign in with Microsoft, site-scoped roles, MFA (section 7) | Z, O | 4 | Must |
| Full audit trail | Every change, sign-in, ack, tool run and export with before/after diff; exportable | Z, O | 1 | Must |
| SIEM export | Audit log, problems and events forwarded as syslog (CEF/JSON) or webhook | O | 9 | Should |
| ITSM ticketing | Open, update and close tickets from actions; ticket number and link on the problem; two-way status where the system allows (ServiceNow, Jira Service Management, Zoho Desk, Freshservice) | O, Z | 9 | Should |
| Any service desk (connector layer) | Ticketing works through swappable connectors, so changing desks means changing one setting, not the alert rules. Built-in connectors for common desks; a generic REST/webhook connector with field mapping and templates for any other; email-to-ticket as the lowest common denominator; inbound webhook so the desk can push status, comments and change windows back. Ticket ids stored per problem, so history survives a desk change. Routing: tickets are assigned from the host's tags (Category Network → network admin, Servers → systems admin, Owner team, Site), setting desk department/team/assignee/priority via the API; one ticket per problem (correlated situation = one ticket), updates and recovery go on the same ticket, flapping never opens a new one. Email-to-ticket fallback: subject carries tags, e.g. "\[Sentinel\]\[Network\]\[High\] annex-dist-01 down", so the desk's own assignment rules can route on it | owner | 8 | Must |
| AI assistants (MCP server) | **Started 2026-12-29** (`docs/dev/ai-assistants.md`): the connection with a key of its own for each assistant, proposals, and signing in from Claude's and ChatGPT's own apps. Sentinel is an MCP server so a person's own AI subscription (Claude, ChatGPT, GitHub Copilot, Gemini, or local models via the bridge; admin picks allowed apps) can diagnose and propose changes. Two ways to connect: (1) local bridge (recommended): small sentinel-mcp program on the admin's PC for Claude Desktop / Claude Code, signs in as that person with MFA, Sentinel stays internal; (2) remote custom connector for claude.ai/web/phone, off by default: Claude connects from Anthropic's cloud, so only /mcp is exposed on 443 to Anthropic's published IP ranges, OAuth + MFA per person. Claude acts as the signed-in person (role and site scope). Permission tiers: Look and Diagnose allowed; small actions and changes are proposals that wait for a person's approval (with Claude's reasoning and a test against history); port actions, config pushes, credentials, users, auth, backups/restore and deletes are "Explains only": the AI writes exact steps/commands and opens the right Sentinel screen pre-filled, but the person presses the button. Remote connector works behind a reverse proxy or tunnel (e.g. Cloudflare Tunnel + Nginx Proxy Manager): separate hostname publishing only /mcp, Cloudflare WAF rule allows only enabled AI vendors' IP ranges, Sentinel trusts the visitor-IP header only from the tunnel, proxy must not buffer streaming (built-in proxy check). Device-sourced text passed as untrusted. Kill switch, rate limits, every call in the audit log marked "via Claude" | owner (2026-12-10) | 6 | Should |
| Webex Calling connector | Feeds the Phones business service from Webex's cloud APIs: Webex Status API for Calling outages; Devices API for each IP phone's registration state, counted per site against the expected number (a sudden drop is a problem); Detailed Call History API (5 min to 48 h old) for failed and dropped call counts; Calling Media Quality report (next day, needs Pro Pack) for jitter, loss and latency trends in reports. Plus local checks: phone PoE ports via LLDP-MED, voice VLAN DHCP scope use, QoS drops on the voice class, and latency/jitter from Sentinel to Webex Calling endpoints. Field names to be confirmed in phase 0. | owner | 8 | Should |
| CMDB / IPAM sync | Import devices, sites and prefixes from NetBox; push discovered facts back | O | 9 | Should |
| Rackpath connector | Rackpath (the owner's network documentation tool) is the source of truth for racks, patch panels, cables and wall jacks; Sentinel does not draw racks or cables itself. Sentinel reads from it: rack and position per device, and the full path switch port → patch panel → cable → wall jack → room (used by Find a device, problem pages and the 802.1X view). Sentinel sends to it: live port status, speed, PoE, errors and what is plugged in (LLDP/CDP, MAC, user), so Rackpath shows live state on its drawings. "Open in Rackpath" links on hosts and ports; a down link shows the cable path. API designed together with Rackpath; CSV patch map import stays as the fallback for people without Rackpath | owner (2026-12-10) | 7 | Should |
| Config backup and compliance | Pull running configs over SSH nightly, keep versions, diff, alert on change, and check against compliance rules (e.g. "no telnet", "NTP servers set") | L (Oxidized) | 4 | Must |
| Firmware and vulnerability watch | Flag devices whose OS version has known CVEs or is past vendor end-of-life. Uses the makers' own advisories and the vulnerability database and Security page of phase 5; NVD no longer describes most new CVEs in detail (2026) | new | 9 | Should |
| Warranty and lifecycle | Warranty end, purchase date, end-of-support per device with expiry reminders | Z | 3 | Should |
| SLA management | Targets per business service and host group; monthly reports to management with branding | O, Z | 8 | Must |
| Capacity planning | Forecast when links, disks and PoE budgets reach limits | Z | 8 | Should |
| Change and maintenance calendar | Recurring downtime and planned changes on one calendar; problems during a change linked to it | new | 2 | Should |
| Multi-vantage checks | Run a website or service check from the server and from chosen agents at other sites to tell "down" from "down from here" | O | 5 | Should |
| High availability | Active/passive server pair on a replicated PostgreSQL with automatic takeover | Z, O | 9 | Later |
| Disaster recovery | Encrypted backups copied off-box (SMB share, S3-compatible), tested restore procedure | new | 4 | Must |
| API and automation | Full REST API with tokens and scopes, webhooks out, YAML config as code, CLI | Z, O | 1 | Must |
| Grafana and Prometheus | Grafana data source and `/metrics` endpoint | O | 9 | Should |
| Branding | Logo, product name and colors on the UI, reports and status pages | new | 8 | Should |
| Data retention policies | Per data type with size caps and purge; documented storage needs | O | 1 | Must |
| Documentation | Admin guide, user guide, API reference and runbook generated with each release | new | 4 | Must |
| Accessibility | WCAG 2.1 AA for every page | new | 1 | Must |
| Surveillance dashboard (built-in, TV) | A wall-friendly matrix: rows are sites or groups, columns are categories (Network, Servers, Power, Websites); each cell shows how many hosts have problems out of the total, colored by the worst | O | 2 | Must |
| Availability by category | Rolling 24 h and 30 day availability per category and site, outage-based, shown on the overview | O | 2 | Must |

## 10. Documentation and built-in help

Documentation is written in the same pull request as the feature it describes; a phase is not done until its docs are.

| Feature | Detail | Source | Phase | Priority |
| --- | --- | --- | --- | --- |
| Built-in help wiki | A **Help** section inside Sentinel: how-to articles ("Add a switch", "Silence alerts for patching", "Find where a PC is plugged in", "Restore a backup"), concepts and reference, organized by task | new | 0 onward | Must |
| Instant search | Search box in the top bar and on the Help page searches articles and pages together, with typo tolerance; results jump to the right heading | new | 1 | Must |
| Context help | A "?" on every page opens the articles for that page in a side panel without leaving it; empty states link to the how-to | new | 1 | Must |
| Your own articles | Admins add local articles (runbooks, "who to call for the fiber") in Markdown with images; kept private to the install and included in backups | new | 2 | Must |
| Runbook links | A problem shows the runbook article linked to its service, rule or device profile | new | 2 | Must |
| Docs as code | Articles live in the repo as Markdown (`docs/user/`), built into the binary and searchable offline; versioned with each release | new | 0 | Must |
| Developer docs | Architecture, crate guide, data model, API reference (OpenAPI), how to add a device profile, release process, in `docs/dev/` | new | 0 onward | Must |
| Changelog in the app | "What's new" after each upgrade, linked to the articles it changed | new | 4 | Should |
| Screenshots kept current | Playwright captures the screenshots used in articles on each release, from the demo database | new | 4 | Should |
