# Phase 0 protocol spikes

Question: can three young Rust crates carry Sentinel 2's network side?
Run date 2026-12-10, against `deploy/snmpsim` (of Sentinel 1, since removed) (Python snmpsim 1.2.2, 30
simulated devices on UDP 1161-1190) and hand-built flow packets.

```
cd v2
cargo run -p protocol-spikes --bin snmp            # needs the simulator running
cargo run -p protocol-spikes --bin mib
cargo run --release -p protocol-spikes --bin netflow
```

All three are MIT OR Apache-2.0 and need Rust 1.88 or newer, which the
workspace now requires. All are pre-1.0, so pin exact minor versions and
expect API changes on upgrades.

## async-snmp 0.19.1: go

| Check | Result |
| --- | --- |
| v2c GET sysName | `sim-edgeswitch` |
| GETBULK walk of ifTable | 728 varbinds in about 0.2 s |
| SNMPv3 authPriv (SHA-1 + AES-128) | works with the simulator's v3 user |
| Wrong community | clean error, no hang or panic |
| 30 devices walked at once | 10,920 varbinds, 0 failures, about 2.5 s (the Python simulator is the bottleneck) |

Notes for the build:
- A wrong community took 5 s although the request timeout was 0.5 s: the
  default retry policy multiplies it. Set retries explicitly per device
  profile so a dead device can't stall a poll cycle.
- Has trap/inform receiving, SHA-2 auth, AES-192/256 and a shared UDP
  transport, which phase 3 (traps) and the 25k-port scale target need.
- Not yet tried: agents that refuse a whole GET over one value (v1's
  `GetEach` workaround for Tripp Lite), and engine-ID discovery against
  real Cisco and FortiGate gear. Both belong in the phase 2 device tests.

## async-snmp 0.20.0, second look (phase 3, A1): go

Run date 2026-12-24, against `crates/sentinel-simdevice` and Net-SNMP 5.9.4's
`snmpd`.

```
cargo run --release -p protocol-spikes --bin snmp_devices
cargo run --release -p protocol-spikes --bin snmp_devices 127.0.0.1:11161   # and a real agent
```

The real agent needs these lines in `snmpd.conf` (made-up passwords):

```
agentAddress udp:127.0.0.1:11161
createUser aes128 SHA-256 "authpass123" AES "privpass123"
createUser aes256 SHA-512 "authpass123" AES-256 "privpass123"
createUser aes256c SHA-512 "authpass123" AES-256-C "privpass123"
rouser aes128 priv
rouser aes256 priv
rouser aes256c priv
```

| Check | Result |
| --- | --- |
| Agent that refuses a whole GET over one value | the request fails with `badValue at index 2`; asked one at a time, the rest answers |
| Dead device, closed port, silent device | exactly timeout x (retries + 1): 1.0 s with no retry, 2.0 s with one. A closed port is not noticed sooner |
| Wrong community | the same as no answer; nothing can tell the two apart |
| SNMPv3, right sign-in | 4 to 7 ms including engine discovery, with SHA-512 and both kinds of AES-256 |
| SNMPv3, unknown user or wrong password | times out, but the error says why ("unknown user name", "wrong digest") |
| SNMPv3, wrong privacy password | times out with no hint |
| SNMPv3, device wants privacy and gets none | `authorizationError` at once |
| Restarted device, engine known from before | the first request after the restart works |
| Contexts (`vlan-10`) | answered from that context |
| 500 switches with 52 ports each, one UDP socket | 520,000 values, none lost, 0.31 s with 64 devices at once, 0.43 s with all 500 |

Notes for the build:
- Set the timeout and retries ourselves: `Retry::none()` or `fixed`.
- Fall back to one value at a time when an answer has an error status, and
  count any error status as "the device answers".
- Say "wrong user or password" only when the timeout carries a rejection;
  for v1 and v2c say "no answer, or a wrong community".
- Share one socket and one engine cache between all devices; ask for a 4 MB
  receive buffer.
- Still to do: the same run against real gear.

## mib-rs 0.10.0: go

| Check | Result |
| --- | --- |
| Load the 18 IETF modules v1 ships (`backend/internal/mib/ietf`) | 40 ms, 20 minor diagnostics |
| Name to OID and back | `ifHCInOctets`, `ifOperStatus`, `sysUpTime`, `upsBatteryStatus`, `ifDescr.7` all round-trip |
| Uploaded MIB with a missing import | loads in the default permissive mode and still resolves the object |

Notes for the build:
- Permissive by default, which suits "upload a vendor MIB and go". The
  "Custom SNMP checks" upload preview should show the diagnostics list and
  offer strict mode in Advanced.
- Diagnostics carry module, severity and source range, enough for the
  preview to point at the bad line.
- Table index codecs (`IndexSchema`, `BoundIndexCodec`) cover the
  ifIndex/entPhysicalIndex decoding v1 does by hand.

## netflow_parser 1.0.6: go, with one setting

| Check | Result |
| --- | --- |
| NetFlow v5, 30 flows | decoded correctly |
| IPFIX template, then data | 20 of 20 records decoded |
| IPFIX data before its template | 0 records and **no error** (silently dropped) |
| 20,000 random packets | no panic, errors reported |
| Throughput on one core (release) | IPFIX about 8 million records/s; v5 far faster |

Notes for the build:
- Data that arrives before its template (exporter or Sentinel restart) is
  dropped silently by default. Turn on the parser's pending-flow cache and
  count drops per exporter on the Traffic health page.
- Keep one parser per exporter (template state is per source), and set the
  template-cache and field-count limits: flow packets are untrusted input.
- Throughput is far beyond the planned load, so one collector task is enough
  for phase 6.

## Skeleton sizes

Release builds of the phase 0 skeleton: `sentinel-server` 1.9 MB,
`sentinel-agent` 0.35 MB (stripped, thin LTO). The agent budget is about
10 MB.

# Phase 5 spikes (A1)

What could be tried without test machines, 2026-12-26. Still open, because they
need real servers: every Windows value under the service account, what a
Windows Update search costs, whether Windows and systemd say that a shutdown is
on purpose, the wait through a real Cloudflare Tunnel, and Redfish, Proxmox and
Prism Central with read-only accounts.

## Word: docx-rs 0.4.22: go

MIT, 870,000 downloads in 90 days. A report with a logo, a heading, a header,
page numbers and a table of 60 rows took 1 ms; LibreOffice opened it and drew it
right. The trial program was 4.5 MB in all. Hostile text (`<b>&"`) and Japanese
came out as text. It has not been opened in Word itself yet.

## PDF: Typst 0.15.1 through typst-as-lib 0.18.1: go, with two notes

The same report took 20 ms (47 KB, fonts included). Text given as a value is
never read as Typst code: `#read("/etc/passwd")` in a comment was printed as it
is. So the template is ours and every word from people or devices goes in as a
value, never into the template's text.

- **It adds about 50 MB to the server's program**, with its fonts. Put it
  behind a crate of its own (`sentinel-reports`), and look at which fonts are
  needed.
- **The fonts have no Japanese or Chinese**: boxes were printed. Say so in the
  Help article, or let an administrator add a font.

## MSI on Linux: wixl 0.103 (msitools): go

LGPL, a program we only run while building, so it does not touch our license, and
WiX with its maintenance fee is not needed. It made a 64-bit MSI with the
service under its own account (`NT SERVICE\SentinelAgent`), upgrades, and
registry values. It has not been installed on Windows yet. wixl leaves out some
things without failing:

- `Hidden` and `Secure` on a property are ignored, with only a message. Without
  them the **install token would stand in the installer's log**. `msibuild -q`
  can write `MsiHiddenProperties` and `SecureCustomProperties` afterward; the
  build must check with `msiinfo` that both are there.
- Restarting the service after a crash cannot be set. The agent does that
  itself when it is installed.

## The 50 second wait behind a proxy: go

With the real agent and server:

| In between | What happened |
| --- | --- |
| nginx 1.24 with its own settings (60 s) | Each wait is held for the full 50 s |
| nginx that gives up after 30 s | One error 504, then the agent waits 25 s at a time by itself |

Nginx Proxy Manager gives up after 90 s, and Cloudflare after
[125 s](https://developers.cloudflare.com/fundamentals/reference/connection-limits/)
below Enterprise, so both leave room.

## Windows Update without a search

Microsoft's page on
[`Online`](https://learn.microsoft.com/en-us/windows/win32/api/wuapi/nf-wuapi-iupdatesearcher-put_online)
only says that it decides whether a search goes online. Whether an offline
search gives what Windows last found has to be tried on a real server.

# Media server spikes (L1 of the later plan)

Tried on 2026-12-27 on test servers of our own with two short test films: Silo built
from its source (commit d5b08d2b, pre-release), Jellyfin 12.4.0 and Plex 1.43.6
(not claimed, so without an account and without Plex Pass). **Still open, because they
need a real server:** Plex with a token and a transcode,
and all three with a large library.

## Silo: go

Added on 2026-12-29, same version: somebody watched a film that had to be converted, through
its Jellyfin port. `admin/sessions` had everything the page needs, and the read-only key was
enough for every question that Sentinel asks. The recorded answers are in
`v2/crates/sentinel-media/recorded/silo`.

`Authorization: Bearer sa_...`. A key with only `admin:monitor:read` was tried against a
full administrator's key:

| What | Under `/api/v2/` | Read-only key |
| --- | --- | --- |
| Start time, PostgreSQL and Redis with their delay, errors and warnings of 24 h | `admin/server/status` | Yes |
| CPU, load, memory, disks (without their paths), network, GPU | `admin/system/resources` | Yes |
| Who is watching | `admin/sessions` | Yes |
| Streams and bandwidth sent, over time | `admin/stats/timeseries` | Yes |
| Plays, top titles | `admin/stats/playback-activity`, `top-activity` | Yes |
| History, failed starts and buffering | `admin/playback-history`, `admin/insights/problems` | Yes |
| Libraries by name with their number of titles | `admin/insights/library` | Yes |
| Every film with file size | `admin/catalog/items` | Yes, in pages |
| Users, nodes | `admin/users`, `admin/nodes/summary` | Yes |
| Version | `system/info` | Yes, as a commit |
| Totals of films, shows, files and storage in one answer | `admin/stats` | **No, 403** |
| Tasks, logs, build number, library settings | `admin/tasks`, `admin/logs/app`, `admin/system/build`, `libraries` | **No, 403** |

- Making a library with that key was refused (403), so it does only read.
- `admin/users` also gives e-mail addresses. Keep the number, not the answer.
- `/metrics` is on a port of its own, off by default and without a sign-in: not used.

## Jellyfin: go

`Authorization: MediaBrowser Token="..."`. `/health` needs no key. With one: version and
waiting restart (`/System/Info`), free and used space per library
(`/System/Info/Storage`), films, shows and episodes (`/Items/Counts`), who is watching with
bit rate and why it is transcoded (`/Sessions`), 20 tasks with their last run
(`/ScheduledTasks`), sign-ins and errors (`/System/ActivityLog/Entries`), users.

- **Every key can change everything**: the key started a library scan. There is no
  read-only one.
- A folder that does not exist yet has free space `-1`: that is "not known", not full.
- Not there: CPU, memory, uptime, playback history. `HasUpdateAvailable` was always false;
  whether it still works was not found out.

## Plex: go, but less of it was tried

`/identity` needs no token. `X-Plex-Token` for the rest: who is watching
(`/status/sessions`), history (`/status/sessions/history/all`), libraries, size per
library (`/media/providers?includeStorage=1`), tasks (`/butler`), work going on
(`/activities`), a waiting update (`/updater/status`), number of transcodes (`/`).

- CPU, memory and total bandwidth (`/statistics/...`) answered 404 without Plex Pass.
- Without `Accept: application/json` the answers are XML.
- Not there: free disk space, uptime, errors.

## Later additions: go, tried on empty servers

- **Emby 4.10.3.0**, key in `X-Emby-Token`, paths under `/emby`: `/System/Info`, `/Sessions`,
  `/Items/Counts`, `/ScheduledTasks`, `/System/ActivityLog/Entries`,
  `/Library/VirtualFolders`, `/Users/Query`.
- **Audiobookshelf**, bearer token: `/healthcheck` and `/status` without one; under `/api`
  `users/online`, `sessions`, `sessions/open`, `tasks`, `backups`. Tried with a person's
  sign-in, not yet with an API key.
- **Navidrome 0.66.0**: `/ping` without a sign-in, `/rest/getNowPlaying` with a user and
  password, `/metrics` when it is turned on.
- **Sonarr 4.0.20 and Radarr 7.1.2** (`/api/v3`), **Prowlarr 3.2.1** (`/api/v1`), key in
  `X-Api-Key`; `/ping` needs none. `system/status`, `health`, `history`; Sonarr and Radarr
  also `diskspace`, `queue/status`, `wanted/missing`, `system/task`, `system/backup`;
  Prowlarr `indexer`, `indexerstatus`, `indexerstats`, `applications`. The same key made a
  tag (201), so it is not read-only. `update` gave 500 here: do not depend on it.
- **Seerr 3.5.2**, `X-Api-Key`: `/api/v1/status` without one. `request/count`,
  `issue/count`, `settings/about`, `settings/jobs` gave 403 until there was an
  administrator (added to its database by hand for this test).
