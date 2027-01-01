# Sentinel: notes for Claude Code (and any other contributor)

Read this first in every session, whichever account you are on. The repo is
the shared memory: anything a later session needs goes here or in `v2/docs/`,
never only in a chat.

- **Plan:** `v2/docs/plan.md` (decisions D1 to D20, phases, pages, security design).
- **Features:** `v2/docs/feature-list.md` (every feature, source, phase, priority).
- **Current phase:** `v2/docs/plans/phase-3-network-snmp.md` (task list; pick
  the next `todo` task, one task per PR, follow its "How to work this plan").
  Phases 1 and 2 are done: `phase-1-core-model.md`,
  `phase-2-problems-alerting.md`.
- **Next phase:** `v2/docs/plans/phase-4-discovery-map.md` (started
  2026-12-24 with the owner's go, next to the last tasks of phase 3).
- **Phase 5:** `v2/docs/plans/phase-5-servers.md` (started 2026-12-26 with the
  owner's go, next to phase 4; its migrations are 0200 to 0299).
- **AI assistants (MCP):** `v2/docs/dev/ai-assistants.md` (from phase 6, brought forward by the
  owner on 2026-12-29). A new API endpoint has to be put in a class in
  `assistants/catalog.rs`, or a test fails.
- **Look ahead:** `v2/docs/plans/look-ahead.md` (what phases 4 to 9 need from
  earlier ones; read it before writing or changing a phase plan).
- **Page designs:** `v2/docs/mockups/phase-N/` (renders of the locked mockups).
- **Spikes:** `v2/spikes/README.md` (findings on async-snmp, mib-rs, netflow_parser).

## What Sentinel is

One self-hosted platform that monitors switches, routers, firewalls, UPSes,
servers, VMs, websites and services, and tells the right person what broke,
why and what else it took down. It borrows Zabbix's visibility and
notifications, LibreNMS's NetFlow and discovery, Nagios's easy add-and-pick,
Checkmk's discovery and folders, OpenNMS's correlation and business services.
Target scale: about 500 network devices, 300 servers, 10 sites, 25,000 ports.
For small IT teams and homelabs alike.

## Hard rules

1. **Rust first.** Server and agent are Rust. Only the web UI is TypeScript/React.
   PostgreSQL 16 + TimescaleDB. One central server; agents push to it. No
   remote pollers (removed by decision).
2. **US English everywhere** (UI, docs, code comments, commits): color,
   center, fiber, license, neighbor, behavior, utilization, virtualization.
   The UI says "Media", never "Medium".
3. **Simple by default.** Works with no setup; rarely needed options go under
   an "Advanced" fold; merge overlapping features instead of adding pages.
   No template-first workflows.
4. **Documented or not done.** Every page has a "?" linked to a Help article.
   A feature's how-to and developer notes ship in the same PR. No phase is
   done until its Help articles exist.
5. **Security is tier 0.** Sentinel can hold write access to switches.
   Read-only by default, write features off by default with a separate login,
   fixed command templates, secrets outside the database,
   tamper-evident audit log, agents that sign their reports, all device data treated as
   untrusted input, `unsafe` forbidden. See "Security design" in the plan.
   The second step is asked for once, at sign-in, never again for an action; the audit log says who
   did it (owner, 2026-12-29).
6. **Local accounts are first-class.** Never assume a Windows domain. First-run
   setup creates a local admin; Active Directory and Microsoft sign-in are
   optional and set up in Admin > Authentication.
7. **No work network details in the repo.** It is public. Use example names:
   HQ, Annex, `core-sw-01`, `ahv-01`, `10.20.x.x`, `example.org`. Security
   problems are reported privately (see `SECURITY.md`), never in issues.
8. **Racks, patch panels and cables belong to Rackpath**, the owner's separate
   documentation tool. Sentinel never draws them; it reads paths from Rackpath
   and sends live port state back (phase 7 connector).
9. **List pages fill the page height** (no empty space below a table). The
   network map must never overlap boxes or labels; layout is tested.
10. **Easter eggs** are welcome but never in reports, tickets, TV mode,
    status pages or the audit log, and always switch-off-able. In alerts only the
    last line, off until an administrator turns it on (owner, 2026-12-28).

## Branches and workflow

- Sentinel 2 is on **`main`**, in the `v2/` folder (owner, 2026-12-28; until
  then on the branch `v2`, which takes no more changes).
- Feature work: branch from `main`, open a PR into `main`. CI must be green.
  Every merge whose tests pass on `main` is published as the `edge` image that installs
  run (see "Publishing" in `docs/dev/deploy.md`).
- Sentinel 1 (Go) was removed on 2026-12-28 (owner). Pages, Help and the README
  say "Sentinel", without a 2. "v1" in the plans means that first Sentinel. Its
  agent is still on some servers, so the installers of ours move it aside.
- No tag `v2.x` before numbered releases exist (phase 4 plan, H8).
- Each phase ends with a sandbox deploy the owner signs off before the next.
- Ask the owner before merging, before changing production, and before
  anything outward-facing.

## Commands (from `v2/`)

```
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked                  # database tests skip without a database
./scripts/test-db.sh                 # all tests against a throwaway TimescaleDB (Docker)
./scripts/test-db.sh --prepare       # refresh .sqlx/ after changing a query or migration
cd web && npm ci && npx tsc --noEmit && npx eslint src build e2e site --max-warnings 0 && npx vitest run && npx vite build
cd web && npx playwright test        # browser tests; starts scripts/demo.sh (needs Docker and a build)
./scripts/demo.sh                    # look around: demo data on http://127.0.0.1:3199
```

Never run npm as root. Simulated SNMP devices: `docs/dev/simulated-devices.md`.

## Layout

| Path | What |
| --- | --- |
| `crates/sentinel-core` | Wire types shared by server and agent |
| `crates/sentinel-server` | Central server (axum) |
| `crates/sentinel-probes` | Network checks that measure (ICMP, TCP, HTTP, TLS certificates, DNS, domain expiry over RDAP/WHOIS); states are judged in `sentinel-server/src/probes.rs` (see `docs/dev/probes.md`) |
| `crates/sentinel-report` | A report as headings, words, figures, tables and charts, drawn as PDF (Typst) and Word; pure (see `docs/dev/reports.md`) |
| `crates/sentinel-notify` | Alert channels: Teams, Webex, ntfy, SMS by email gateway, webhook. Sends one message and says whether to retry; no database (see `docs/dev/alert-channels.md`) |
| `crates/sentinel-nagios` | Reads Nagios configuration files (pure; see `docs/dev/nagios-import.md`) |
| `crates/sentinel-tickets` | Ticketing connectors: Zoho Desk first (see `docs/dev/ticketing.md`) |
| `crates/sentinel-state` | State engine: states, thresholds, soft/hard, flapping, stale, trigger expressions (pure; see `docs/dev/state-engine.md`, `docs/dev/triggers.md`) |
| `crates/sentinel-store` | Database: sqlx pool, migration runner, queries (see `docs/dev/database.md`) |
| `migrations/` | SQL migrations `NNNN_name.sql`; never edit one already on `main` |
| `.sqlx/` | Cached query metadata so builds need no database; commit it |
| `scripts/` | `test-db.sh` (tests against a throwaway TimescaleDB), `demo.sh` (server with demo data) |
| `help/` | Help articles (Markdown) for administrators and users; list each one in `help/index.json` or the web build fails |
| `crates/sentinel-snmp` | Asks network devices over SNMP; the only crate that does, and it never writes (see `docs/dev/snmp.md`) |
| `crates/sentinel-ssh` | Signs in to network devices over SSH and types a fixed list of commands that read; the only crate that does (see `docs/dev/config-backup.md`) |
| `crates/sentinel-directory` | Asks Active Directory over LDAPS who someone is, their groups and whether a password is right; the only crate that does, and it never writes (see `docs/dev/active-directory.md`) |
| `crates/sentinel-configs` | Configurations of devices as text: what changes by itself, comparing, hiding secrets, rules (pure; see `docs/dev/config-backup.md`) |
| `crates/sentinel-profiles` | Device profiles: the YAML format, which one a device gets, and those that ship (pure; see `docs/dev/device-profiles.md`) |
| `crates/sentinel-map` | The network map: from devices and links to a drawing in which nothing overlaps (pure; see `docs/dev/network-map.md`) |
| `crates/sentinel-simdevice` | Simulated devices for tests (SNMP, a command line over SSH, and an Active Directory), and the tool that records a real device without its private data (see `docs/dev/simulated-devices.md`) |
| `crates/sentinel-media` | Asks media servers (Silo first) how they are; it only reads, no database (see `docs/dev/media-servers.md`) |
| `crates/sentinel-virt` | Asks hypervisors (Proxmox first) about their nodes, machines, storage and backups; it only reads, no database (see `docs/dev/virtualization.md`) |
| `crates/sentinel-loadtest` | Load test tool: synthetic targets, seeding, push senders, report (test servers only; see `docs/dev/load-test.md`) |
| `crates/sentinel-offsite` | Copies of the backups on a share (SMB) or in S3 storage (see `docs/dev/backups.md`) |
| `crates/sentinel-backup` | Backups: encrypted file, backup key, which to keep, and `pg_dump`, the only program the server may start; the agent's updater runs the package manager (see `docs/dev/backups.md`) |
| `crates/sentinel-agent` | Linux and Windows agent; footprint budget under 2 % CPU, 64 MB, ~10 MB binary |
| `crates/sentinel-winapi` | Windows calls of the agent that have no safe wrapper; the only crate that may use `unsafe` (see `docs/dev/agent.md`) |
| `web/` | React UI (see `docs/dev/web.md`); pages listed in `web/src/app/pages.ts`, kit in `web/src/ui` |
| `web/site/` | The public website (GitHub Pages): home page and the wiki, made from `help/` (see `docs/dev/website.md`) |
| `spikes/` | Throwaway experiments and their findings |
| `docs/` | Plan and feature list (source of truth), phase plans in `docs/plans/`, page designs in `docs/mockups/`, developer notes in `docs/dev/` |

## UI conventions

- Colors only through theme tokens in `web/src/theme/theme.css`; dark is the
  default, light is the second theme. No raw hex in components.
- Component files export components only; hooks and helpers go in `.ts` files.
- A menu inside a page is grouped like the sidebar: use `app/SubMenu.tsx`,
  never a list of its own (owner, 2026-12-25).
- Status is never color alone: icon or word as well.
- Logo: the "watchtower eye", a flaming eye with a small network in its pupil,
  between two flared spires. `web/public/logo.svg` is the simple version (browser
  tab, 32 px and under), `web/public/logo-large.webp` the detailed one; the
  master is `docs/assets/sentinel-logo.svg`. Keep it our own drawing: no film art.
  The moving eyes of the sign-in page and the sidebar are made from the master too (`web/scripts/watching-eye.mjs`).
  The home screen icons of phones too (`web/scripts/app-icons.mjs`).
  No `<use>` in the SVGs: dashboards such as Homarr strip it.

## Phases (short)

0 groundwork (done) · 1 core model (done) · 2 problems and alerting (done) ·
3 network (SNMP; now) · 4 discovery, maps and v1
cut-over · 5 servers (agent, hypervisors) · 6 flows · 7 events (syslog,
traps, event rules) · 8 business services and reports · 9 enterprise.
Details and exit criteria are in the plan.
