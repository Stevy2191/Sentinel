<p><img src="v2/docs/assets/sentinel-logo.png" alt="Sentinel logo: a watchful eye of fire on a tower" width="160" height="160"></p>

# Sentinel

**Self-hosted network and server monitoring, written in Rust.** Switches, routers,
firewalls, Wi-Fi, UPSes, printers, Linux and Windows servers, containers and websites, in
one place, with alerts that reach the right person.

[![Checks](https://github.com/Stevy2191/Sentinel/actions/workflows/v2.yml/badge.svg?branch=main)](https://github.com/Stevy2191/Sentinel/actions/workflows/v2.yml)
![Status: in development](https://img.shields.io/badge/status-in%20development-orange)
![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue)

![The Overview: a one-line verdict, hosts and services in trouble, and the active problems](v2/docs/screenshots/overview.png)

Sentinel takes the best ideas from Zabbix, LibreNMS, Nagios, Checkmk and OpenNMS and
keeps them simple: add a device, pick what to watch, and get sensible defaults without
working through templates. One central server does the polling; a small Rust agent on
each Linux or Windows server pushes its data in. It runs on your own hardware, and works
just as well for a homelab as for a multi-site organization.

> **This is Sentinel 2, and it is still being built.** What is listed under
> [What it does today](#what-it-does-today) works now. Do not open it to the internet yet:
> its security testing is still to come. There is no numbered release; an install follows
> the newest state of `main`.

## Install

You need a 64-bit Linux machine with 2 CPUs, 4 GB of memory and 20 GB of disk, and
[Docker with the Compose plugin](https://docs.docker.com/engine/install/). Then run:

```sh
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/setup.sh
sh setup.sh
```

Does it say that Docker does not answer? Put `sudo` before `sh`.

The script asks where to install, and offers the folder you are in. Then it asks how people and servers will reach Sentinel:

| Choice | When |
|---|---|
| **1. Your own proxy** | You have Nginx Proxy Manager, Traefik, Caddy or another one, and it takes care of HTTPS |
| **2. Caddy, next to Sentinel** | You have no proxy. HTTPS with a certificate that each computer and server has to trust once |
| **3. Only http** | A quick look. Nothing is encrypted, and agents cannot be installed on servers |

It starts Sentinel and its database, and shows the address
and a **setup code**. Run it again to choose something else; your data and settings stay.

The full guide, with Proxmox, proxy settings and an install without the script, is
**[Install with Docker Compose](v2/help/install-with-docker-compose.md)**.

> `install.sh`, `repair.sh`, `.env.example` and the `docker-compose` files at the top of
> this repository belong to Sentinel 1. Do not use them for a new install.

### Update

In the folder of Sentinel (`docker compose ls` shows it):

```sh
docker compose pull
docker compose up -d
```

Sentinel makes a backup of its database before an update changes it.

## First steps

1. **Make your account.** Open the address, enter the setup code and follow
   [first-run setup](v2/help/first-run-setup.md).
2. **Save the backup key.** Sentinel backs itself up every night, encrypted; without the
   key nobody can open those backups. See [Backups](v2/help/backups.md).
3. **Add a device.** Choose **Hosts > Add host**, or let
   [Discovery](v2/help/discovery.md) look through a subnet. Sentinel shows what it found,
   and you pick what to monitor.
4. **Add your servers.** **Hosts > Add host > Server** gives you one command to run on a
   Linux or Windows server. See [Install the agent](v2/help/install-the-agent.md).
5. **Say who gets alerts.** Each person chooses how and when they are reached. See
   [Alerts](v2/help/alerts.md).

## What it does today

**Network**
- Switches, routers, firewalls, access points, UPSes and printers over SNMP, with
  [profiles](v2/help/device-profiles.md) that know what to read from Cisco, FortiGate,
  Ubiquiti, Aruba, HP, APC, Eaton, Tripp Lite and others.
- A [network map](v2/help/network-map.md) that draws itself, [front panels](v2/help/front-panels.md)
  of switches, and a page for each port.
- [Find a device](v2/help/find-a-device.md): which switch, port and wall jack something is
  plugged into.
- Nightly [configuration backup](v2/help/config-backup.md) of switches and firewalls, with
  what changed and rules that a configuration must follow.
- [Latency](v2/help/latency.md) graphs, VPN tunnels, IP SLA and QoS, address use, and
  [network tools](v2/help/network-tools.md) such as ping and traceroute.

**Servers**
- An [agent](v2/help/install-the-agent.md) for Linux and Windows: CPU, memory, disks,
  network and system services. It opens no port and does not run as root. Sentinel can
  [update it](v2/help/agents.md#update-the-agents).
- [Docker containers](v2/help/docker.md) on Linux servers, when you turn it on.

**Websites and services**
- [Websites](v2/help/website-checks.md), [ports](v2/help/ping-and-port-checks.md),
  [DNS](v2/help/dns-checks.md), [certificates](v2/help/certificate-checks.md) and
  [domain names](v2/help/domain-expiry.md) before they expire.
- [Push checks](v2/help/push-checks.md) that notice when a backup or scheduled job did not run.
- [Outside services](v2/help/outside-services.md), such as Zoom or GitHub: is it them or us?

**Problems and alerts**
- [One outage, one alert](v2/help/one-outage-one-alert.md): you hear about the switch, not
  about everything behind it.
- Alerts by email, text message, Teams, Webex, Slack, Discord, ntfy, Pushover, PagerDuty
  and [more](v2/help/alert-channels.md), with escalation, planned
  [downtime](v2/help/downtime.md) and optional [on-call](v2/help/on-call.md).
- Tickets in [Zoho Desk](v2/help/zoho-desk.md), one for each problem.

**Security and care**
- Two-step sign-in, on or off per person, with an authenticator app or a
  [passkey](v2/help/passkeys.md); [sign-in with Microsoft](v2/help/sign-in-with-microsoft.md)
  is optional.
- [Roles](v2/help/users-and-roles.md) for each site, an [audit log](v2/help/audit-log.md),
  and [earlier versions](v2/help/earlier-versions.md) of the configuration to go back to.
- It only reads from your network devices and never changes them.
- Encrypted nightly [backups](v2/help/backups.md), and a way to
  [restore](v2/help/restore.md) them.
- [Import from Nagios](v2/help/moving-from-nagios.md), a [REST API](v2/help/api.md) and
  [webhooks](v2/help/webhooks.md).

### Coming later

Active Directory sign-in, hypervisors (Proxmox and Nutanix), Windows roles, Nagios plugins,
waiting updates and known vulnerabilities per server, NetFlow and sFlow traffic, syslog
and SNMP traps, business services, and reports for leadership. The
**[plan](v2/docs/plan.md)** has the phases and the
**[feature list](v2/docs/feature-list.md)** has everything.

## Screenshots

The real app, running with made-up sites, devices and people.

<table>
  <tr>
    <td colspan="2"><a href="v2/docs/screenshots/network-map.png"><img src="v2/docs/screenshots/network-map.png" alt="Network map: internet, firewall, core switches and the annex behind a broken link"></a><br><sub>Network map, drawn by itself, with the use of each link</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/host-detail.png"><img src="v2/docs/screenshots/host-detail.png" alt="A switch with its numbers, front panel and graphs"></a><br><sub>A switch, with its front panel</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/server.png"><img src="v2/docs/screenshots/server.png" alt="A server with CPU, memory, its fullest disk and network, and a day of graphs"></a><br><sub>A server with the agent</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/hosts.png"><img src="v2/docs/screenshots/hosts.png" alt="Hosts list with states, kinds, services and the last 24 hours"></a><br><sub>Hosts, whatever is wrong at the top</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/add-host.png"><img src="v2/docs/screenshots/add-host.png" alt="Choosing what to monitor: server, network device, UPS, printer, website and more"></a><br><sub>Choose what to monitor, then fill in a short form</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/problems.png"><img src="v2/docs/screenshots/problems.png" alt="Problems list, the worst first"></a><br><sub>Problems, the worst first</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/problem.png"><img src="v2/docs/screenshots/problem.png" alt="A switch that is down: what happened, quick actions and a graph with the start marked"></a><br><sub>One problem, with everything known about it</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/dashboards.png"><img src="v2/docs/screenshots/dashboards.png" alt="Surveillance: every site, the servers and the worst problems"></a><br><sub>Surveillance, for a screen on the wall</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/service-detail.png"><img src="v2/docs/screenshots/service-detail.png" alt="A ping check with graphs of round trip and packet loss"></a><br><sub>One check, with graphs</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/folders.png"><img src="v2/docs/screenshots/folders.png" alt="Folders and sites with the settings their hosts take from them"></a><br><sub>Folders and sites</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/audit.png"><img src="v2/docs/screenshots/audit.png" alt="Audit log of who changed what, and from where"></a><br><sub>Audit log</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/help.png"><img src="v2/docs/screenshots/help.png" alt="Help wiki home with search and articles by topic"></a><br><sub>Built-in Help wiki</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/sign-in.png"><img src="v2/docs/screenshots/sign-in.png" alt="Sign-in page with the watchtower eye above the form"></a><br><sub>Sign in, with a password or a passkey</sub></td>
  </tr>
</table>

<details>
<summary>Design previews of pages that are not built yet</summary>

<table>
  <tr>
    <td width="50%"><a href="v2/docs/screenshots/previews/flows.png"><img src="v2/docs/screenshots/previews/flows.png" alt="Design preview: traffic flows by application and talker"></a><br><sub>Traffic flows (phase 6)</sub></td>
    <td width="50%"><a href="v2/docs/screenshots/previews/event-rules.png"><img src="v2/docs/screenshots/previews/event-rules.png" alt="Design preview: event rule builder with a plain-words summary and test results"></a><br><sub>Event rules (phase 7)</sub></td>
  </tr>
  <tr>
    <td colspan="2"><a href="v2/docs/screenshots/previews/incident-report.png"><img src="v2/docs/screenshots/previews/incident-report.png" alt="Design preview: incident report ready for leadership"></a><br><sub>Incident report (phase 5)</sub></td>
  </tr>
</table>

<sub>Drawn from the approved page designs with sample data. The built pages may differ in
detail.</sub>

</details>

## Something not working?

Check **[Troubleshooting](v2/help/troubleshooting.md)** first, for example when the
sign-in page's animation does not move. It is also in Sentinel's own Help. If your
problem is not there, [open an issue](https://github.com/Stevy2191/Sentinel/issues).
Report security problems privately: see [SECURITY.md](SECURITY.md).

## Building from source

```sh
git clone https://github.com/Stevy2191/Sentinel
cd Sentinel/v2
(cd web && npm ci && npm run build)
cargo build --release          # server and agent
```

Needs Rust 1.100 or newer and Node 22. Checks, layout and the rules for
contributors are in **[v2/README.md](v2/README.md)** and **[v2/CLAUDE.md](v2/CLAUDE.md)**.

## Documentation

The **[Help articles](v2/help)** are also in Sentinel itself, behind the **?** on every page.

| Read this | For |
|---|---|
| [v2/docs/plan.md](v2/docs/plan.md) | The plan: goals, design decisions, security design, the 10 build phases |
| [v2/docs/feature-list.md](v2/docs/feature-list.md) | Every feature, with its phase and priority |
| [v2/README.md](v2/README.md) | The Rust workspace and web UI layout, and how to run the checks |
| [v2/CLAUDE.md](v2/CLAUDE.md) | Build rules for everyone working on Sentinel 2 |
| [SECURITY.md](SECURITY.md) | Reporting a vulnerability privately |

## Sentinel 1

The first Sentinel, written in Go, gets no more updates. Its code is on the
[`v1`](https://github.com/Stevy2191/Sentinel/tree/v1) branch, and its old documentation is
in [docs/README-v1.md](docs/README-v1.md). A new install of Sentinel 2 starts empty: it
does not take over data from Sentinel 1.

## License

Sentinel is licensed under the **GNU Affero General Public License v3.0** (see
[LICENSE](LICENSE)). If you run a modified version as a network service, you must offer
its source to the people who use it.
