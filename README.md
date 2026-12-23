<p><img src="v2/docs/assets/sentinel-logo.png" alt="Sentinel logo: a watchful eye of fire on a tower" width="160" height="160"></p>

# Sentinel

**Self-hosted network and server monitoring, written in Rust.** Switches, routers,
firewalls, Wi-Fi, UPSes, Linux and Windows servers, websites and business services, in
one place, with alerts that reach the right person and reports you can hand to
leadership.

[![CI](https://github.com/Stevy2191/Sentinel/actions/workflows/ci.yml/badge.svg)](https://github.com/Stevy2191/Sentinel/actions/workflows/ci.yml)
[![v2 (Rust)](https://github.com/Stevy2191/Sentinel/actions/workflows/v2.yml/badge.svg?branch=v2)](https://github.com/Stevy2191/Sentinel/actions/workflows/v2.yml)
![Status: in development](https://img.shields.io/badge/status-in%20development-orange)
![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue)

![The Overview: business service verdict, active problems, problem trends and Sentinel's own health](v2/docs/screenshots/overview.png)

Sentinel 2 takes the best ideas from Zabbix, LibreNMS, Nagios, Checkmk and OpenNMS and
keeps them simple: add a device, pick what to watch, and get sensible defaults without
working through templates. One central server does the polling; a small Rust agent on
each Linux or Windows server pushes its data in. It runs on your own hardware, and works
just as well for a homelab as for a multi-site organization.

> **Sentinel 2 is being built now, on the [`v2`](https://github.com/Stevy2191/Sentinel/tree/v2)
> branch.** The screenshots are design previews of the finished app, rendered from the
> approved page designs with sample data. The current release is Sentinel 1 (Go) on
> `main`: see **[GETTING_STARTED.md](GETTING_STARTED.md)** and the
> **[Sentinel 1 README](docs/README-v1.md)**.

## Download

There is no Sentinel 2 release yet. It will ship two ways: a Docker Compose stack
(server, web UI, PostgreSQL with TimescaleDB), or `.deb` and `.rpm` packages that run
the server as a systemd service and set up the database for you. Agents come as a
Windows installer and Linux packages. Progress
by phase is in the **[plan](v2/docs/plan.md)**.

Sentinel 1 is available today: **[GETTING_STARTED.md](GETTING_STARTED.md)** has the
install steps.

## Your first device in five steps

1. **Run first-time setup**: create your local admin account (Active Directory and
   Microsoft sign-in are optional, added later under Integrations).
2. **Add a device**: type its name or address, or paste a list, or scan a subnet.
   Sentinel shows what it found and you **pick what to monitor** before saving.
3. **Install the agent** on your servers with the one-line command Sentinel gives you,
   and approve it if its token wasn't pre-trusted.
4. **Say who gets alerts**: each person sets their own media (email, Teams, Webex, SMS,
   phone call) and hours; the first to acknowledge a problem claims it.
5. **Watch it work**: the Overview, the network map and the Problems page fill in on
   their own, and the TV wall dashboard is ready for the NOC screen.

## Highlights

**Monitoring**
- SNMP, ping, HTTP, DNS, TCP, certificate and SSH checks, agent metrics for Linux and
  Windows, and the Nagios plugins you already have.
- Device profiles that know what to collect, with a preview before anything is imported.
- Hypervisors (Nutanix and Proxmox first), UPSes, Wi-Fi, firewalls and HA pairs.
- Custom SNMP checks from a MIB file, without a tree browser unless you want one.

**Problems and alerting**
- One problem per real fault: a downed site becomes "Site unreachable", not 200 alerts.
- Event rules with a test against the last 7 or 30 days, a dry run, versions and a
  "Why did or didn't this alert?" trace.
- Alerts by email, Teams, Webex, SMS, voice call and webhooks; on-call rotations are
  optional.
- Vendor-neutral ticketing: one ticket per problem, routed by tags to the right person.

**Network**
- Automatic network maps (organization and site level) with a layout that never
  overlaps.
- NetFlow, sFlow and IPFIX traffic with application names.
- Find a device: who is signed in, which port and wall jack, and its history.
- Network tools, guided troubleshooting and packet capture with a decoded view.
- Redundancy watch: know when traffic moves to a backup link or HA member.

**Reports**
- Incident reports for leadership, with an editable summary and root cause over locked
  facts, exported to PDF or Word.
- Availability, SLA and capacity reports, scheduled or on demand.

**Security**
- Sentinel is treated as a tier-0 system: read-only by default, a write kill switch,
  MFA everywhere, secrets outside the database, mutual TLS for agents and a
  tamper-evident audit log.
- Switch port actions (bounce, shut, PoE, VLAN) exist but are off by default and need
  their own login.

The full list is in **[v2/docs/feature-list.md](v2/docs/feature-list.md)**, and the phases
are in the **[plan](v2/docs/plan.md)**.

<details>
<summary>More screenshots</summary>

<table>
  <tr>
    <td colspan="2"><a href="v2/docs/screenshots/network-map.png"><img src="v2/docs/screenshots/network-map.png" alt="Organization network map with every site and its links"></a><br><sub>Network map: the whole organization</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/problems.png"><img src="v2/docs/screenshots/problems.png" alt="Problems list"></a><br><sub>Problems</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/problem-detail.png"><img src="v2/docs/screenshots/problem-detail.png" alt="A problem with its evidence and quick actions"></a><br><sub>Problem detail with quick actions</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/hosts.png"><img src="v2/docs/screenshots/hosts.png" alt="Hosts list"></a><br><sub>Hosts</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/host-detail.png"><img src="v2/docs/screenshots/host-detail.png" alt="One host with its services and recent events"></a><br><sub>Host detail</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/network-map-site.png"><img src="v2/docs/screenshots/network-map-site.png" alt="Site network map in tiers"></a><br><sub>Network map: one site</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/flows.png"><img src="v2/docs/screenshots/flows.png" alt="Traffic flows by application and talker"></a><br><sub>Traffic flows</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/add-device.png"><img src="v2/docs/screenshots/add-device.png" alt="Adding a device and picking what to monitor"></a><br><sub>Add a device and pick what to monitor</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/find-a-device.png"><img src="v2/docs/screenshots/find-a-device.png" alt="Finding a device: user, port, wall jack and history"></a><br><sub>Find a device</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/event-rules.png"><img src="v2/docs/screenshots/event-rules.png" alt="Event rule builder with a plain-words summary and test results"></a><br><sub>Event rules</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/incident-report.png"><img src="v2/docs/screenshots/incident-report.png" alt="Incident report ready for leadership"></a><br><sub>Incident report</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/tv-wall.png"><img src="v2/docs/screenshots/tv-wall.png" alt="TV wall dashboard with one row per site"></a><br><sub>TV wall dashboard</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/sign-in.png"><img src="v2/docs/screenshots/sign-in.png" alt="Sign-in page with passkey option"></a><br><sub>Sign in</sub></td>
  </tr>
</table>

<sub>Design previews rendered from the approved page designs, with sample sites,
devices and people. The built app will follow them closely but may differ in detail.</sub>

</details>

## Building from source

```sh
git clone -b v2 https://github.com/Stevy2191/Sentinel
cd Sentinel/v2
cargo build --release          # server and agent
cd web && npm ci && npm run build
```

Needs a recent stable Rust (1.88 or newer) and Node 20. Checks, layout and the rules for
contributors are in **[v2/README.md](v2/README.md)** and **[v2/CLAUDE.md](v2/CLAUDE.md)**.

## Documentation

| Read this | For |
|---|---|
| [v2/docs/plan.md](v2/docs/plan.md) | The Sentinel 2 plan: goals, design decisions, security design, the 10 build phases |
| [v2/docs/feature-list.md](v2/docs/feature-list.md) | Every planned feature, with its phase and priority |
| [v2/README.md](v2/README.md) | The Rust workspace and web UI layout, and how to run the checks |
| [v2/CLAUDE.md](v2/CLAUDE.md) | Build rules for everyone working on Sentinel 2 |
| [v2/spikes/README.md](v2/spikes/README.md) | Phase 0 findings on the SNMP, flow and syslog libraries |
| [GETTING_STARTED.md](GETTING_STARTED.md) | Installing and running Sentinel 1 (the current release) |
| [docs/README-v1.md](docs/README-v1.md) | Sentinel 1 features, API and deployment |
| [SECURITY.md](SECURITY.md) | Reporting a vulnerability privately |

## License

Sentinel is licensed under the **GNU Affero General Public License v3.0** (see
[LICENSE](LICENSE)). If you run a modified version as a network service, you must offer
its source to the people who use it.
