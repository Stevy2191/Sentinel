# The agent (developer notes, phase 5)

`crates/sentinel-agent` is one small program for Linux and Windows. What it
will do is in the [phase 5 plan](../plans/phase-5-servers.md); this page
grows with it.

## Builds (P5-A2)

| System | Target | Notes |
| --- | --- | --- |
| Linux amd64 | `x86_64-unknown-linux-musl` | One static program, the same for every distribution |
| Linux arm64 | `aarch64-unknown-linux-musl` | The same; built and tested on a real ARM machine in CI |
| Windows amd64 | `x86_64-pc-windows-msvc` in CI's tests, `x86_64-pc-windows-gnu` in the image | Server 2016 and newer. The C runtime is inside (`.cargo/config.toml`), so nothing has to be installed first |

`.github/workflows/v2-agent.yml` runs clippy and the tests on all three, builds
the release program and runs `scripts/check-agent.sh` on it: it starts, is at
most 12 MB and needs no libraries of the system. The programs are kept for a
week as artifacts of the run, to try out.

From a Linux machine, without Windows:

```
rustup target add x86_64-unknown-linux-musl x86_64-pc-windows-msvc
cargo test -p sentinel-agent --target x86_64-unknown-linux-musl
cargo clippy -p sentinel-agent -p sentinel-winapi --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

The last one checks the Windows code without building a program. It stops
working once a dependency **for Windows** has C code in it. The Linux agent has
some, for TLS, and needs `musl-gcc` (Debian and Ubuntu: `musl-tools`).

## `unsafe` and Windows

`unsafe` is forbidden in the workspace. Windows has calls without a safe
wrapper, so `crates/sentinel-winapi` is the one exception, with rules of its
own that clippy enforces: every block says why it is sound, and holds one
call. Its test `every_other_crate_takes_the_workspace_lints` fails when
another crate leaves out the workspace's lints.

Put something there only when neither the standard library nor a safe crate
has it. A function there returns plain values; what they mean is decided in
the agent, where it can be tested on Linux too.

## The program (P5-B3)

```
sentinel-agent run [--config FILE] [--state FOLDER]    # Linux: what systemd starts
sentinel-agent status [--wait SECONDS]                 # does it report, and if not, why
sentinel-agent setup --server ... --token ...          # what the installers run: writes agent.toml and the token
sentinel-agent service                                 # Windows: only its service manager starts this
```

| File | Linux | Windows |
| --- | --- | --- |
| `agent.toml`: `server = "https://sentinel.example.org"` | `/etc/sentinel-agent/` | `%ProgramData%\Sentinel Agent\` |
| `agent.key` (the private key), `server.key` (whom to believe), `install-token` until the agent is trusted, `agent.machine` (the UUID that the key was made on) | `/var/lib/sentinel-agent/` | `state\` beside it |
| Log | The journal | `state\agent.log`, 5 MB and the one before |

Everything else is set in Sentinel. Plain `http` only works to the same machine.

| Module | What |
| --- | --- |
| `engine.rs` | One thread: a sample every 10 s, a report every 30 s (or as set in Sentinel), a look at itself every minute. What each answer of the server leads to is `not_taken` |
| `link.rs` | One HTTPS request; `ask` seals the message and opens the answer. An answer that the server did not sign counts as none |
| `identity.rs` | Keys, token, and the number that goes up. The number is not saved: it is the clock, or above what the server saw last |
| `machine.rs` | Name, system, UUID, network cards |
| `sample.rs` | From counters to speeds, and averages over a minute |
| `system.rs`, `system/` | How the system is at one moment: what each system can say, without root |
| `dbus.rs` | Questions to systemd over D-Bus, by hand |
| `leaving.rs` | Whether the whole system stops |
| `listen.rs` | The request that waits at the server |
| `status.rs` | `sentinel-agent status`. The agent leaves `status.json` in its folder; the way to the server is tried at that moment |
| `setup.rs` | `sentinel-agent setup`: settings, token, and on Windows the folders |
| `backlog.rs` | What waits on disk while the server is away |
| `budget.rs` | Under 2 % of one core and 64 MB |

- **Certificates** are checked against those the system trusts, so a company's
  own authority works. Linux uses rustls; Windows its own TLS, which also takes
  the proxy that Windows is set to. `proxy` in `agent.toml` wins; without it, on
  Linux, `HTTPS_PROXY`, which a service usually does not have.
- **When the server is away** the agent tries again after 5 s, then up to every
  minute, each agent a little different, so that they do not all return at
  once. What it measured meanwhile waits on disk, see below.
- **When it was revoked** it asks once an hour. A token that was put there since
  makes it ask at once, with a new key (C7). A token is gone after it was turned
  away, so a restart is not taken for a new installation.
- **Budget.** Five minutes in a row over 2 % CPU: samples half as often, at most
  6 times slower, and back when there is room. Five over 64 MB: it ends, and
  the service manager starts it again.
- **Stopping** (SIGTERM, Windows' stop, Ctrl+C) takes at most as long as a
  request that is under way, 30 s.
- `package/sentinel-agent.service` is the systemd unit. The service in Windows
  is called `SentinelAgent`; its `extern` entry is in `sentinel-winapi`.

### Packages for Linux (P5-C1)

`crates/sentinel-agent/package/` has all of it: `nfpm.yaml` describes the `.deb`
and the `.rpm`, `install.sh` is the one command. `scripts/package-agent.sh` makes
the packages, and a `.tar.gz` for systems with neither. The `Dockerfile` builds
the agent for both processors with Zig as the C compiler, and puts the packages
beside the web interface, so Sentinel hands them out at `/agent/` and nobody
needs the internet.

- `GET /install.sh` (`agents/install.rs`) is the script with this server's
  address in it: `general.external_url`, or the address it was asked at. Only
  characters that a shell does not read otherwise get in.
- The package makes the user `sentinel-agent` (systemd-sysusers), the state folder.
  The service starts only after `setup`.
- Before each start `which-machine.sh` writes the machine's UUID to
  `/run/sentinel-agent/` as root, since the agent may not read it. The folder is
  root's: in one of the agent's own, a link could lead root to another file. In a
  container it writes none, because that is the UUID of the server below.
- Running the script again updates the agent, without a token.
- Removing the package keeps key and settings; `purge` (Debian) removes them.
- `status` ends with 0 when the host reports, 1 when something is wrong and 3
  when it waits, for approval or for the first answer.
- `scripts/try-agent.ts` installs it for real, in containers with systemd, against
  an empty server. CI runs it with the image that it has built
  (`v2-image.yml`).

### Signed releases (P5-C3)

A server hands out the packages, but does not vouch for them: whoever breaks into
it could put others there. So the image has `release.txt` beside them, a list of
their SHA-256 and a number that goes up, and `release.sig`, which signs it with a
key that no server has. `sentinel-core::agent::release` reads both, and the agent
only installs by itself what one of the `RELEASE_KEYS` in it signed (C4). The first
install goes by HTTPS and the command that a person ran.

- The private key is the secret `AGENT_RELEASE_KEY` of the GitHub repository, with a
  copy that the owner keeps somewhere safe. `v2-image.yml` signs on a push to `v2`
  only. Who can push there, or change the secret, can send programs to the hosts, so
  the GitHub account needs its second step.
- An image that someone builds alone is not signed. Its agents work, and are
  updated with the install command.
- `sentinel-agent release FOLDER` says whether the files in a folder are signed and
  complete. `scripts/sign-agent-release.sh` signs.
- The list also has the programs inside the packages (`linux-amd64/sentinel-agent`),
  so that a server can tell which agents are older than its own.

**A new key**: on any Linux machine,
`openssl genpkey -algorithm ed25519 -out release-key.pem` makes it. The public half
is `openssl pkey -in release-key.pem -pubout -outform DER | tail -c 32 | base64 |
tr '+/' '-_' | tr -d '='`.

**To replace it**, for example every few years:

1. Add the new public half to `RELEASE_KEYS`, and the new key as the secret
   `AGENT_RELEASE_KEY_NEXT`. Releases have two signatures now.
2. When every agent has this version, move the new key to `AGENT_RELEASE_KEY`,
   delete the other secret and take the old public half out.

If the key was stolen, take the old public half out at once instead, and update the
agents with the install command.

### Updating itself (P5-C4)

The server says "update" (`What::Update`) and nothing more. Then:

1. The agent (`update.rs`) gets `release.txt`, `release.sig` and its own kind of
   package from `/agent/` on the server, checks them, puts them in its folder and
   writes `update-ready`. It has no rights to do more. Reports go on meanwhile.
2. systemd sees that file (`sentinel-agent-update.path`) and starts
   `sentinel-agent update` as root (`updater.rs`). It takes the files out of the
   agent's reach, checks them again, and refuses a release whose number is not
   above the one in `/var/lib/sentinel-agent-update/number`.
3. It keeps the program as `previous`, installs the package with `dpkg`, `rpm` or
   `place.sh`, and starts the agent.
4. The new agent must get an answer from the server within 5 minutes. Otherwise the
   previous program comes back, and `failed` says why.

**On Windows** it is the same with other means:

- `update-ready` is not needed. The agent's account may start one service,
  `SentinelAgentUpdate`, which runs as the system, and has no other right over it.
  `sentinel-agent service-rights` says so to Windows; the MSI runs it on every
  installation, because an update makes the services anew.
- That service only starts a copy of the program, `update\updater.exe`, and ends: the
  installer has to stop both services and to replace the program. The copy runs
  `msiexec`, whose log is `update\install.log`.
- After going back, Windows still takes the new package for installed: installing it once
  more changes nothing. So when the program is the same afterward, the updater, and
  `install.ps1` too, ask again with `REINSTALL=ALL`.
- The updater's folder is `C:\Program Files\Sentinel Agent\update`, not in
  `C:\ProgramData`, where anyone may make a folder first.
- The updater deletes nothing in the agent's folder: with links, whoever has the agent's
  account could have it delete other files. The agent tidies up when it starts.
- `scripts/try-agent.ps1` tries it in CI, also going back. Nothing answers as Sentinel
  there, so the test writes that part of `status.json` itself.

`Enroll`, which every start sends, has the SHA-256 of the running program and what
`failed` says. The server compares the first with its own `release.txt`.

**On the server** (`agents/updates.rs`): `POST /agents/update` takes ids, or none for
all, and writes `agent.update` in the audit log for each. One goes alone. When it is back
with the new program, the others follow, one every 2 seconds; when it failed, they are
left alone. What goes on is in memory: after a restart of the server, those not
told yet are still behind and can be updated again.

- Only `updater.rs`, `scripts.rs`, `packages.rs` and `disk_health.rs` start programs (`clippy.toml`
  refuses it everywhere else). None of its words come from the server or the agent.
- `/etc/sentinel-agent/release-keys` holds more public keys, one on a line, for who
  builds an image alone. CI uses it to try a real update.
- An administrator turns updates from Sentinel off on a host with
  `systemctl mask --now sentinel-agent-update.path`, or by disabling the service
  `SentinelAgentUpdate`, which the next installation turns on again. The install command still works.

### The installer for Windows (P5-C2)

`crates/sentinel-agent/package/windows.wxs`. `scripts/package-agent-windows.sh` makes
the MSI on Linux with `wixl`, and the program comes from Zig too, so nothing of
Microsoft's is needed to build.

- **`install.ps1`** is the one command, as `install.sh` is on Linux. It downloads to a
  folder under `Program Files`, where only administrators write, looks at the checksum
  and starts the MSI. It never says `exit`, which would close the person's window.
- **The MSI** takes `SERVER`, `TOKEN` and `PROXY`, installs the service `SentinelAgent`
  under `NT SERVICE\SentinelAgent`, an account that Windows makes for it, and runs
  `sentinel-agent setup` as the system. Without `SERVER` it only updates.
- **`setup`** makes both folders in `C:\ProgramData` with rights of their own
  (`sentinel_winapi::private_folder`): the agent reads its settings and changes only
  `state\`; nobody else but administrators gets in. Everyone may make folders in
  `C:\ProgramData`, so one that an ordinary user made is refused.
- **`service-rights`** has Windows start the service again when it fails, which wixl
  cannot, and lets the agent start its updater.
- **The token** is hidden in the installer's log (`MsiHiddenProperties`, and a flag on
  the action). wixl leaves both out without a word, so the script adds them and stops when
  they are missing. The agent deletes it once it is trusted.
- **Updating** removes the old agent first, whatever its version, also an older or
  the same one: the server decides which agent fits it. Key and settings stay, also
  after removing.
- The account is not in Performance Monitor Users or Event Log Readers yet: no value
  so far needs it (D6 does).
- `scripts/try-agent.ps1` installs, updates and removes it on real Windows Servers in
  CI, with the PowerShell 5.1 that comes along, and fails when a value cannot be read by
  the service's account. On Linux, Wine runs the MSI and the agent well enough to look
  around; it has no owners of files, and no page file.
- **Not signed yet** (C3).

### What it reads on Linux (P5-D1)

| Values | From | Note |
| --- | --- | --- |
| CPU, each core, waiting for a disk, taken by the hypervisor | `/proc/stat` | Waiting for a disk counts as idle, as in `top` |
| Load, uptime | `/proc/loadavg`, `/proc/uptime` | |
| Memory, swap | `/proc/meminfo` | In use is what programs cannot get any more: total less `MemAvailable` |
| File systems: space and places for files | `/proc/self/mountinfo`, `statvfs` | As `df` counts: what is kept for root is not free |
| Disks: read, written, busy, delay | `/proc/diskstats` | Whole disks only (`/sys/block/*/device`), so nothing counts twice |
| RAID, ZFS pools (P5-D5) | `/sys/block/md*/md`, `/proc/spl/kstat/zfs/*/state` | `raid_state`. Not in a container (`/run/systemd/container`), which sees those of its host. The state of a pool stays `ONLINE` while it counts errors, and does not tell of a resilver |
| Network cards: in, out, errors, dropped | `/proc/net/dev` | Those that are hardware; in a container, where none is, what it has |
| Processes, people signed in | `/proc`, `/run/systemd/sessions` | A person with three sessions counts once |
| Services (P5-D3) | systemd over D-Bus | See below |
| Open ports (P5-D3) | `sock_diag` of the kernel | See below |

- **Left out:** file systems from another host (asking about one waits forever
  when that host is away), those in memory, those of containers and snaps,
  sticks, and those that are mounted when someone looks (`autofs`).
- **Services** (`system/services.rs`, `system/services/systemd.rs`): asked every 25 seconds, and at once for **Check
  now**. `service_state` has one word for each service that starts by itself (its file
  is `enabled`), and for everything that failed or is restarted again and again, of any
  kind of unit. `services_trouble` names those in trouble, or says `none`.
  A stopped one is trouble when it is of a type that stays (`notify`, `forking`, or
  `simple` that systemd would restart). Not told: `oneshot` and `dbus` ones that do not run,
  those whose conditions do not fit the machine, and `user@`. `simple` with
  `Restart=no` may end by itself, so it is `ended`. So is one that stopped without an error
  while a socket that starts it listens (`TriggeredBy`), such as snapd without snaps or
  libvirtd. With `Restart=always` it must also have ended with a code other than 0, which
  its file has to allow: otherwise somebody stopped it, and a stopped Docker stays trouble
  although it has a socket. Files and types are read
  again every 10 minutes, because systemd reads many files for that. Without D-Bus, as
  in most containers, there are no services.
- **Containers** (`system/docker.rs`, P5-D8): only with `docker = true` in `agent.toml`,
  which `sentinel-agent docker on` writes; without it the socket is never opened. The
  group is given by hand, because the agent starts no programs of the system. A group in the unit file
  would keep the agent from starting where there is no Docker. It asks for the list
  every 25 seconds, and for the details of each (restart policy, restarts, health)
  when its state changed or after 2 minutes, with `GET` over HTTP 1.0. CPU and memory come from the
  control groups, old and new. What goes through network and disks comes from `stats` with
  `one-shot`, about 10 ms for each, and never for longer than 2 seconds together: a Docker
  before 20.10 takes a second or two for each. These four are speeds between two questions
  and have no graphs. `container_state` still says `unhealthy` and `starting`, because checks
  and older servers use it; `container_health` also tells healthy from "has no health check".
  Never add `Config.Env` to `Details`: it often holds passwords. The age of the image comes
  from `/images/{id}/json`, once for each image. Reproducible builds write 1970 or 1980 there, so
  nothing before 2013 counts.
- **Open ports** (`system/ports.rs`, `system/ports/sock_diag.rs`): one word for each in
  `listening_port`, every 25 seconds. The kernel lists them over netlink, as for `ss`, with the
  control group that opened each (Linux 5.8 and newer). That names the service or the container without
  a look into the programs of others, which only root may do. On an older kernel, or with
  control groups of version 1 only, there is no name. Left out: the ports of `ip_local_port_range`, because
  programs get other ones there after each start, but for WireGuard's 51820; and what is in
  `user.slice`. Docker listens itself for its containers; the page finds the container by its ports (`portsOf`).
- **ZFS:** the parts of a pool share its space, so a pool counts as one, at the
  first of its folders. Snapshots and the disks of virtual machines in the pool
  are not seen this way, so the percentage is too low there; what is left is
  right.
- A value that cannot be read is left out, and the log says so once.
- Averages count each sample as long as it lasted. A counter that went back
  started again: that sample is left out.

### Disk health on Linux (P5-D5)

`sentinel-agent look-at-disks` (`disk_health.rs`) asks each disk with `smartctl --json`, once an hour, from
`sentinel-agent-disks.timer`. It writes `found.json` to `/var/lib/sentinel-agent-disks`, and the agent reports that.

- **As root, in a service of its own**, because the kernel lets nobody else ask. It keeps `CAP_SYS_RAWIO` (SATA, SAS) and
  `CAP_SYS_ADMIN` (NVMe), takes no word from the agent or the server, and its folder is root's: the agent's group only reads it.
- **`--nocheck=standby,3`**: a disk that sleeps is not woken, and smartctl ends with 3. The page keeps what the disk said before.
  smartctl's other exit codes also tell of old errors, so only its answer counts.
- **Which disk it is** comes from its `wwid`: after a restart another may be called `sda`, and must not get what the first one said.
- **Left out:** USB, disks that a hypervisor makes up (`MADE_UP`), and those without S.M.A.R.T.
- **`disk_health` is judged here**, by `said`. Sectors (5, 197, 198) only count for hard disks: on SSDs each maker counts
  something else there. "Passed: no" of an NVMe drive also means that it is hot, so the bits of `critical_warning` count instead.
- **Unknown, never healthy**, when nobody looked for 26 hours.
- **To try it without such disks:** QEMU emulates S.M.A.R.T. for `ide-hd` and `nvme`. Give the first `model="Example HDD"`, because
  disks called QEMU are left out. It does not emulate sleep.

### What it reads on Windows (P5-D1)

`system/windows.rs`, through `sentinel-winapi`. No value needs an administrator.

| Values | From | Note |
| --- | --- | --- |
| CPU, each core | `GetSystemTimes`, `NtQuerySystemInformation` | Of a server with more than 64 cores, those of one group of 64 |
| Uptime | `GetTickCount64` | |
| Memory | `GlobalMemoryStatusEx` | What Windows would give back does not count as used |
| Page file, as `swap_pct` | `K32EnumPageFilesW` | Nothing when there is none |
| Volumes: space | `FindFirstVolumeW` and on | Fixed disks that have a letter or a folder; the instance is `C:`. Not the recovery and start partitions, and not a locked one |
| Disks: read, written, busy, delay | `IOCTL_DISK_PERFORMANCE` | The instance is the number that Disk Management shows |
| Network cards: in, out, errors, dropped | `GetIfTable2` | Connected ones that are hardware; without any, as in a container, what there is |
| Open ports (P5-D3) | `GetExtendedTcpTable`, `GetExtendedUdpTable` | From 49152 on they are left out: Windows gives those out. The name is that of the service when its program runs only one, else of the program |
| Services (P5-D3) | `EnumServicesStatusExW`, `QueryServiceConfigW` | See below |
| Processes | `K32GetPerformanceInfo` | People signed in are left out: Windows shows the sessions of others only to administrators, and to the agent's account it says that there are none (error 259) |

**Services** (`system/services/windows.rs`) have the same two values as on Linux, and
the name that Windows shows, such as `Print Spooler`. Only those that start with Windows
are told. One that is stopped is trouble, but not when it has a trigger (it runs when
something happens), nor when it starts delayed and ended without an error, as updaters
do: that is `ended`. In the first 10 minutes of Windows, one that was not started yet
is `starting`. Those that each person has of their own are left out.

Windows has no load, no places for files, and does not say what waited for a disk
or what the hypervisor kept. The checks are in `profiles/windows.yaml`.

### While the server is away (P5-B4)

`backlog.rs` keeps a file for each minute in `waiting/` in the state folder: the
averages, and nothing about now. At most 24 hours and 200 MB; then the oldest
go. Each file is written whole or not at all, so a crash costs one minute at
most. When the disk is full the agent goes on and loses what does not fit.

- **When the server is back**, the newest report goes first. Its answer says how
  much of the backlog may come and when (`Pace`), and so does each answer to
  that. The oldest go first, and a file is removed once the server has it. If
  the answer gets lost it is sent twice; the same value twice changes no
  average.
- **The clock.** A report from this run of the agent is dated by how long ago it
  was, which a clock that is set in between does not change. After a restart
  only the time in the file is left.
- An agent that waits for approval keeps nothing: the server would not take it.
- When the agent stops, the minute that was not sent yet goes to disk too.

Not yet: a problem that came and went while the server was away does not appear
in the host's history. That needs the checks (D2).

`the_agent_and_the_server_understand_each_other` in the server's tests runs the
real agent against the real server.

## How agent and server speak (P5-A3)

`sentinel_core::agent`, used by both sides, so that they always agree.
`frame.rs` is the envelope and `messages.rs` what is inside. The agent asks
over HTTPS and the server answers; the server never calls.

| Agent sends | Number | Server answers with |
| --- | --- | --- |
| `Enroll`: install token, version, what machine it is | 1 | `Enrolled`: settings |
| `Report`: values now, once a minute the averages, own use | 2 | `Taken`: how fast late reports may come |
| `Late`: reports from while the server was away | 3 | `Taken` |
| `Wait`: which settings it has | 4 | `ToDo`: new settings, things to do |

Every answer is an `Answer`: `ok` with the above, `waiting` (for approval, with
the reason when the agent's token works, or when the token is the reason), `later` (busy, keep it) or `refused` with a reason.

### The envelope

A frame is the body of the request and of the answer: 64 bytes that say who,
what, which one and when, then JSON (packed from 1 KB on), then an Ed25519
signature. The layout is at the top of `frame.rs`. It does not depend on HTTP
headers, which a proxy may change, and is the same on disk while it waits.

- The signature covers the **receiver's key** too, which is not in the frame.
  A report for one server means nothing to another.
- An answer is signed by the server and repeats the run and number of what it
  answers. So nobody in between can make one up, or use an old one again.
- The order in which to read is part of the types. `Unverified::parse` gives
  what a frame **claims**, enough to look the agent up. `verify` checks the
  signature. Then the caller checks that the agent is trusted and the number
  is new, and only then calls `read`, which unpacks.

### Run and number

The number goes up with every message. `run` is made up at each start of the
agent. The number alone would not find two copies of one machine for sure: when
both count from the clock they both go up. With `run`, a run that comes back
after another one began means that two are alive. The rules for the server
(B1, B2):

| What comes | What it is |
| --- | --- |
| A number that is not above the last one of its kind of request | Sent again by someone: refused, `old_number` |
| A new run, higher number | The agent restarted, or its machine went back to a snapshot |
| An earlier run, higher number | **Two machines with one key**: both wait for a person |

The agent takes the clock in milliseconds as its number, or one more than the
last when that is higher. So it can lose its memory of the last one without
being locked out. `Wait` counts apart from the others, because it is open while
reports go by.

A machine copied while it runs, memory and all, has the same run twice. Its
name, UUID and network cards are what can tell those apart.

### Older and newer

A new field gets `#[serde(default)]`; a field nobody knows is skipped; a word
nobody knows reads as `Unknown`. So agent and server may differ in version, and
`PROTOCOL` stays at 1. Raise it only for a change that breaks this, and keep
`OLDEST_PROTOCOL` until no agent speaks the old one. The server answers in the
protocol it was asked in. `the_format_stays_as_it_is` fails when the bytes
change.

### Limits

1 MB for a frame, 8 MB unpacked (it stops there, whatever the frame says),
10,000 values in a report, 120 late reports at once. Numbers must be finite.
Both sides check, before sending and after reading; the agent checks its server
too. `random_content_never_panics` changes good messages at random, 20,000
times with a fixed seed.

## Letting an agent in (P5-B1)

`crates/sentinel-server/src/agents.rs` and `agents/` decide, `sentinel-store`'s
`agents.rs` keeps (migration 0200), `api/agent.rs` is the agents' door and
`api/agents.rs` what people do. All an agent sends goes to one address,
`POST /api/v2/agent`, as `application/octet-stream`. That address is left out
of the rule that bodies are JSON, because a frame is signed and no browser
sends it.

**The server's key** is made at first use and kept sealed with the secret key
(`agent_server_key`). It moves along with a backup.

**An install token** (`snta_...`) holds a secret and the server's public key,
so the agent knows from its first message on whom to believe. Only its SHA-256
is kept. It has a folder for new hosts, or one host; how many servers (1 unless
said otherwise), how long (24 hours), and networks. It stops working when the
account of the person who made it is disabled.

### Who is trusted

`intake.rs` looks for the host first: by the token (made for one host), then
the machine's UUID, then its network cards, then name and address together, then
either of them (`hosts_alike`).

| Token | Host found | What happens |
| --- | --- | --- |
| Good | None | A new host in the token's folder; trusted |
| Good | By token, UUID, card, or name and address, without an agent | That host; trusted |
| Good | By token, UUID or card; its agent is silent, or said that it stops | That host; trusted. The old agent is `revoked`, `replaced` |
| Good | It has an agent otherwise | Waits: `host_has_agent`. Approving replaces the old one |
| Good | Only by name, or only by address | Waits: `same_name`, `same_address` |
| Good | More than one, or another than the token's | Waits: `several_hosts`, `other_host` |
| Any | Its agent was found on two machines | Waits: `clone` |
| None | Any; the agent says that it was copied | Waits: `copy` |
| None, unknown, used, expired, revoked, wrong network | Any | Waits, with that as the reason |

While an agent waits it asks again every minute, and is judged anew each time.
Nothing else it sends is taken.

- **UUIDs** are kept in the lower of their two byte orders, so both ways to
  write one are equal. Those that makers left in many machines do not count
  (`machine.rs`), nor do cards that many have, such as Docker's.
- **Names** count up to their first dot, and all that is no letter or number is
  one dash: `Files 01` is `files-01.example.org`.
- **The address** is the one that the machine says it has, not where its message
  came from, which may be a proxy. Alone it does not find a host whose own agent is
  trusted: two sites can have the same private addresses.
- **Name and address** are easy to claim, so together they only let an agent join a
  host while the token's maker may still approve agents. Otherwise it waits: `same_name`.
- **Cards** also match a host without an agent, when a router has its address
  on that card (`arp_stays`). Not when that host's agent gave another UUID.

### Runs, and copied machines

`agent_runs` keeps the last 20 starts of an agent. `next()` in `intake.rs` is
the table above in code, with two additions: a new run must begin above every
number before, so that nothing of a forgotten run comes back; and a message of
an earlier run that is older than the later one's start is only late, not a
second machine.

The agent notices most copies itself: `Identity::is_on` compares the UUID with the
one that the key was made on. On another machine it makes a new key, drops the
original's reports and enrolls with `copied`. So the original never stops. What
follows is for copies that keep the UUID or have none, such as containers.

When two machines have one key, the agent goes to `renew`. Both are told
`new_key`, make one, and enroll again. Then there are two that wait, each with
its own address, and a person picks. `POST /agents/{id}/new-key` does the same
for one machine. A virtual machine that goes back to a snapshot **with memory**
looks like a copy and has to be approved again.

### Taking trust away

Revoking, approving, asking for a new key and making a token need a second step
in the last minutes. A revoked key never works again; the agent has to make
another one. Deleting a host forgets its agent, which then waits like a new one.

### Strangers

The door is open to anyone who reaches the server. Bytes that are no frame, or
not signed for this server, get a plain error. At most 20 wrong messages or new
agents a minute from one address (shared with wrong push tokens), at most 500
that wait, and those not heard of for a week are forgotten.

The audit log has `agent.enroll`, `agent.approve`, `agent.revoke`,
`agent.new_key`, `agent.update`, `agent.cloned`, `agent_token.create` and `agent_token.revoke`.
An agent that only waits is not in it, or strangers could fill it.

## Reports (P5-B2)

`agents/reports.rs` takes `Report` and `Late`. One message is one transaction:
its number counts as used only when there is room in the ingest queue for what
it says ([ingest.md](ingest.md)). When the queue is full the agent hears
`later` and can send the very same bytes again; nothing is lost, and nothing is
counted twice.

- **What values there are** is a list in `sentinel_core::agent::catalog`, used
  by both sides. A name that is not in it is skipped. So an agent cannot fill
  the database with names of its own, and may be newer than its server. Add a
  value there first, with whether there are several of it (`many`) and whether
  the graphs keep it (`graph`). What a network device has too is called the same.
- **Several of one** (disks, cards, cores) are told apart by `instance`, and each
  becomes a series. So a host can have 1,000 of them in a day; what comes after
  that is skipped, and the log says so.
- **Now and graphs.** What a report says about now goes to `device_values`
  ("All data"). The averages over a minute become series of the service
  `@device`, as with a device that is asked over SNMP.
- **The host's clock is not trusted.** Each message says what time the host
  has. All times in it are moved by the difference, and none is later than now.
  The difference is kept as `clock_difference`, in seconds, above zero when the
  host is ahead.
- **Late reports never alert.** They become graphs and nothing else. So does a
  `Report` that is more than 10 minutes old. Reports older than 25 hours are
  dropped.
- **How fast.** An agent may send 20 messages a minute with reports, and 20
  with late ones. Each answer says how much of the backlog may come and when;
  with the queue half full, none. B7 measures whether the numbers are right.
- **A paused host's** agent is told that all is well, and nothing is kept.

Migration 0201 makes the 5-minute and hourly averages again for the last 26 and
30 hours, where something changed. Before, an outage of a few hours would have
stayed a hole in every longer graph.

## Asking an agent for something (P5-B5)

The agent opens no port. It keeps one request (`Wait`) open at the server, in a
thread of its own (`listen.rs`), and the server answers when there is something
to do (`agents/calls.rs`), or after 50 seconds.

- **Settings.** The first answer brings what is set for the host ("Agent reports
  every", on a folder, a rule or the host), and later ones what changed. The
  version is made from the content, so nobody counts. While agents wait, the
  server reads the settings every 3 seconds, once for all of them.
- **Instructions.** `Calls::ask` gives one to the agent of a host, with the
  seconds that it may take, and returns a channel for the outcome. The agent says
  `Done`, with at most 256 KB. An instruction without a result goes out again
  after 15 seconds; the agent remembers the last 100 and does nothing twice.
  There is no "run this command", and there will not be one.
- **Check now** (`POST /hosts/{id}/check-now`) is the first: look, report, done.
- **Trust.** Who asks is checked when the request comes, and again before each
  answer. Revoking ends a waiting request at once.
- **Proxies.** When a request that waited breaks, the next asks for half the time
  (25, 12, 6, 5 seconds), so a proxy that gives up early costs nothing but a few
  more requests.
- **Limits.** 60 of these messages a minute from one agent, 10 open instructions
  for one host. An agent that came back counts once: the newest request wins. A
  request that waits holds no database connection, and a server that stops
  answers all of them first.

The first job that takes time (E6) also has to stop itself on the agent when its
seconds are over. "Check now" does not need that.

## "Agent reports" (P5-B6)

`agents/silence.rs`. Every host with an agent has this check (kind `agent`, part
`reports`). Sentinel adds it when the agent is trusted and removes it when the
agent is revoked; people can pause it, not delete it. Revoking ("Remove the agent")
takes all checks of kind `agent` and the offers along, so that the next agent starts
as a new one does. A host of check mode `agent` is pinged from then on, or not
checked when it does not answer (`reach::without_agent`).

- **OK** with every report. **CRITICAL** when three are missing, 90 seconds at
  least; the stale sweep looks once a minute.
- **One problem.** Whatever else an agent finds (kind `agent`, another part)
  depends on it by itself (view `service_links`), as with "SNMP answers". The sweep
  judges the agent first, and its other checks only with it: they were measured a
  little before the report came, and would be quiet a sweep earlier. One that a
  reporting agent does not find any more is unknown after twice the time.
- **"The agent on web-01 was stopped"** is the title when the agent said so before it
  left (`silence::STOPPED`): the server itself may well run. The host is DOWN all the same.
- **The host check.** A new host is `agent`: up while its agent reports, down with
  the same rule. When the agent's own address is also where it spoke from, nobody
  translated it, so Sentinel tries a ping (`agents/reach.rs`). With an answer the
  host is checked with ping from then on, which tells a dead host from an agent
  that does not run. A host that was there before keeps its check. Without an
  answer, or when something translated the address (a reverse proxy is enough), the
  host gets the agent's own address and stays `agent`: at another site the same
  private address may be another device here, which would answer the ping.
- **Two addresses.** `agents.address` is where it spoke from, `own_address` (C13) what the
  machine says it has. Lists show the second; never decide by it alone, it is only a claim.
- **On purpose.** An agent that is told to stop says `Leave`, and whether the whole
  system stops. Then both checks, and a ping that fails, begin with "The host was
  shut down or restarted on purpose." Windows says so itself. On Linux the agent
  asks systemd over D-Bus (`leaving.rs`, `dbus.rs`), by hand, because it starts no programs of the system.
  Without an answer it says only that the agent stopped.

## Checks of what it reports (P5-D2)

`agents/checks.rs`. What a server is watched for is in a profile, as for a device:
`linux.yaml` and `windows.yaml` in `crates/sentinel-profiles/profiles/`. `match` is `agent: linux` or `agent: windows`, and a
check says `agent: true` and the metric; the catalog in `sentinel-core` knows the
rest. One of people's own for the same system comes first.

- **The agent sends values, the server judges.** Each live report is judged with
  the same code as an SNMP poll (`Sample::judge`, `trend::Past`): the levels of the
  check, of a rule or folder, or of the profile. Rules are at most 3 seconds old.
- **The first whole report adds the checks** that the profile recommends (kind
  `agent`, part `health`), all in one transaction. Whole means with `cpu_pct`: the
  first report after a start lacks what takes two samples. What another check watches
  already gets none, and is not new: the same metric and instance over SNMP, or the same
  name (`News::write`; owner, 2026-12-27). After that nothing is
  added by itself; what is new is an offer (`device_offers`, kind `agent`).
- **Offers and things that are gone** work as with devices, and share
  `devices/remember.rs`: three reports have to say the same.
- **Services and containers** are words. `meaning` in `agents/checks.rs` says which are a problem: the
  one check for all is a warning, one for a single service is critical.
- **Not monitored** (owner, 2026-12-29): the switch on the page ignores the offer of a `service_state`.
  The agent does not know of it and names all in trouble in `services_trouble`, so `without` in
  `agents/checks.rs` makes that text again from `service_state`, with the same states as the
  agent (`failed`, `stopped`, `restarting`). A check of one service still counts.
- **A port** (`listening_port`) is only offered. When it is missing in three reports that have other ports, its
  check is critical and not "gone": that it closed is what the check is for.
- **"Restarted"** is a WARNING while the uptime is under 15 minutes, and its problem
  is only Information (`Verdict::Notice`; owner, 2026-12-27). On a network device
  it stays a problem of severity Warning. A host with an agent is a server, also when
  the check reads it over SNMP (`Shared::is_server`).
- **Silence:** they become unknown after the same time as "Agent reports", on which
  they depend.
- **Late reports become graphs only.** A problem that came and went while the
  server was away is in the graph, and not in the history of problems.
- A host with both SNMP and an agent has one value for a metric that both give:
  the newest. Its checks are apart.

### Which programs use the most (P5-D14)

While CPU or memory is at 70 % or more, `system/top.rs` in the agent adds two words to
the report: `top_cpu` and `top_memory`, up to five programs with their percentage of the
whole server. Processor time takes two looks, 10 seconds apart. Linux reads `stat`, `status`
and `cgroup` of each process, Windows gives the list in one call (`sentinel_winapi::programs`).
Below 70 % nothing of this runs. Memory is what a program has for itself (`RssAnon`, the private
working set), so shared memory does not count more than once.

Names only: a command line can have a password in it. A program chooses its own name, so
control characters and commas are taken out, and pages and messages treat it as any other text from a host.
The server puts the words behind what the CPU and Memory checks say while they are a
problem, and does not keep them as values.

### Files and folders (P5-D12)

A check of kind `agent` with part `file`: a path that a person typed, and what is wrong
there (`agents/files.rs` in the server, with the settings and how they are judged).

- **Where.** `check_path` in `sentinel-core` says which paths an agent may be asked for, and
  the server, the agent's `Watched::set` and `LookAt` all use it. It wants a whole path, `*` and `?`
  only in the last part, no `..`, and never one that begins with `//` or `\\`: that is another server, and Windows
  would sign in there. At most 50 on one server.
- **How the agent gets them.** They are in its `Settings`, so it has them within
  seconds. An old agent leaves them out; after three reports the check says that it may need an update.
- **How it looks** (`watched.rs`). In a thread of its own, because a share that is away
  holds whoever asks. After two minutes the check says that the disk gave no answer; the rest of the
  report is not late. It looks once a minute, or a hundred times less often than a look
  takes. It stops at 100,000 files or 20 seconds, and the state then is `there, not all of it`: what depends on the
  newest file is then unknown, and not a problem.
- The path itself may be a link; links in a folder are not followed. Only what
  the system says about a file is read (`metadata`), never the file.
- **Before saving**, `POST /hosts/{id}/agent/look` asks the agent (`What::LookAt`), so a
  person sees what is there. It is for those who may change the host.

A path that is not there is critical. The levels are warnings. What the agent
may not see is unknown: its account needs access, and its `/tmp` is one of its own
(`PrivateTmp`).

### Programs by name (P5-D9)

`Settings.programs` has the names that somebody wants checked, and the agent counts them at each
sample (`system/watch.rs`): `program_count`, `program_cpu_pct` and `program_memory`, by the name as it was typed.
The check has part `program` (`agents/programs.rs` in the server). The list of what runs, `What::Programs`, is
what the same look at the system finds; `POST /hosts/{id}/agent/programs` asks for it, for the page.

- Only names, never command lines: they may have passwords in them. So two programs in Java look alike.
- Linux keeps 15 bytes of a name, and a longer one that somebody typed is compared with those.
- When the system hides its programs (`hidepid`), nothing is sent. A count of 0 would be a false alarm.

### Log files (P5-D10)

`Settings.logs` says which files to search and for what: texts for a warning, for critical, and those that never count,
without regard to capital letters and with `*` for anything (`agent/logs.rs` in `sentinel-core`). There are no regular expressions: the
library is larger than all the rest of this. The agent (`searched.rs`) looks once a minute, in a thread of its own.

- **Where.** Only in folders of `logs` in `agent.toml`, which `sentinel-agent logs allow` writes. Both the folder
  and the file are resolved first, so a link does not lead out. Never in the agent's own folder.
- **Only what is new.** The first look goes to the end of the file. After that it goes on where it was, also after a
  restart (`logs.json` in the agent's folder). After a day without a look it starts at the end again.
- **Rotation.** A file is known by a hash of its first 256 bytes, not by its name, because Windows has no number for a file
  that the standard library gives. It stays open between two looks, so its end is read after it got another name. When the
  agent was off while that happened, that end is missed. One that was emptied, or has a new start, is read from its start.
- **`*` in the name** follows the 20 files that were written last.
- **How much.** 64 MB of a file in one look; of more, the older part is left out and the check says so. A line without an end waits for it.
- **What it sends.** `log_state`, how many lines (`log_lines`, with a graph), and for warning and critical how long ago
  the last one was, and that line with two before and two after it, of 300 characters each. The lines are for the check's
  output and are not kept as values (`EXPLAIN` in `agents/reports.rs`).

The server (`agents/logs.rs`) makes it a problem for one hour after the last line, or as long as somebody chose. The agent answers by
the path, so a host has one check for each path.

### Scripts of one's own (P5-E1)

Files in `checks` beside `agent.toml` are run once a minute (`scripts.rs`), and each line that they print is a check
(`agent/scripts.rs` in `sentinel-core` reads it). `script_check` is how it is and its text, `script_numbers` what
it measured, and `script_state` whether a file could be run and read.

- **The server can neither add nor name a script.** On Linux each file and its folder must belong to root, and
  nobody else may write to them; on Windows the installer gives the folder those rights. Links are refused.
- They run one after the other as the agent's own account, with no input, in a process group of their own. After 30 seconds
  all of the group is stopped, and also what is left when the script ends. 256 KB of output are read.
- In a folder inside whose name is a number they run each so many seconds. Until then their last lines are sent.
- The unit's limits hold for them too: no new rights (so no `sudo`), 128 MB together with the agent. `OOMPolicy=continue` and
  `oom_score_adj` see to it that a script goes and not the agent.
- The server offers each name as a check (`profiles/linux.yaml`, `windows.yaml`), and its output is the text of the script.
  The numbers are series of the check itself, and are not kept as values of the host. They count among the names that a host can have in a day.
- A check that no script prints any more is unknown, never OK.

### Updates that wait, on Linux (P5-F1)

`sentinel-agent look-for-updates` (`packages.rs`) asks the package manager what it would install, once an hour, from the
timer `sentinel-agent-packages.timer`. It writes `found.json` to `/var/lib/sentinel-agent-packages`, and the agent reports
that: `updates_waiting`, `updates_security`, `updates_names`, `restart_needed` and more.

- **A service of its own**, because dnf alone needs more memory than the agent may use. It has no network except on Arch (below), so it can only
  use the lists that the host has, and it cannot see the agent's key.
- **apt:** `apt-get -s dist-upgrade`. An update is for security when it comes from an archive with "security" in its name.
  What apt keeps back does not count. **dnf:** `dnf -C repoquery --upgrades`, and once more with `--security`. Both work without root.
- **`updates_looked_age`** is how long ago the host itself got its lists. Without that, 0 updates means nothing.
  When the package manager fails, or nobody looked for a day, `updates_state` says so and no number is sent.
- **`updates_security_age`** counts from when Sentinel first saw a security update of a package. A newer one of the same package does not start it anew.
- **`restart_needed`** is yes when a newer kernel of the same kind is installed, or when `/run/reboot-required` or `/run/reboot-needed` (SUSE) is there. In a container only the latter counts.
- **zypper:** `list-updates --all`; which of them are for security comes from what the needed security patches replace
  (`zypper info -t patch`). When zypper had to skip a source it says 106, and that counts as failed.
- **pacman:** to renew the package lists of Arch without updating it breaks it, so the agent has lists of its own in
  `/var/lib/sentinel-agent-packages/pacman`, twice a day from the first of the host's mirrors that answers. Only there `place.sh` gives the
  service the network (`sentinel-agent-packages.service.d/lists.conf`). Without an answer the old lists are used, and `updates_looked_age` tells their age.
- **Arch and Tumbleweed do not say what is for security**, so they send no `updates_security`: 0 would be wrong.

### Scheduled jobs (P5-D13)

The agent asks systemd once a minute for its timers (`system/jobs.rs`): `job_state` is how what a
timer starts went the last time, `job_age` how long ago it began. A check of one has part `job`
(`agents/jobs.rs` in the server), and works like that of a file: `agents/own.rs` knows both. Nothing is
offered by itself, because a failed job is already named by the check "Services".

- After a start of the system the result of a unit is gone, so `worked` then only means that nothing failed since.
- Cron keeps no result, and an account with few rights sees almost no tasks of Windows. For both the page
  leads to a push check.

## The pages (P5-I1, I2)

- **Hosts > Agents** (`web/src/pages/Agents.tsx`) reads `GET /api/v2/agents` whole and
  filters in the browser: there are some hundreds at most. `silent`, and what the agent
  uses itself, are worked out when asked: a trusted agent is silent after the same time
  as "Agent reports".
- **Add a server** (`web/src/pages/AddServer.tsx`) makes a token and shows the command.
  The address in it comes with the token, and is the same as in `install.sh`; the tab for Windows has the same token.
  Commands for Linux are written with sudo, and `LinuxCommand` takes it out for root. It starts
  that way on a host that looks like Proxmox VE (`isProxmox`: its name, or a web page on port 8006).
- `agents.token_id` is the token an agent came with, also when it did not let it in. The
  page asks for the agents every 3 seconds and shows those with its own token, so two
  people who add servers at the same time each see theirs.
- The checks start with the first whole report, as without the page (`agents/checks.rs`).
  The list on the page (`web/src/agents/watching.ts`) is `GET /hosts/{id}/offers`, and
  saving sends only what was changed. Closing the page loses nothing.

- **Add a check** (`web/src/pages/AddCheck.tsx`) has a kind on the left for what works, and
  its form. A file is a check of its own (`agents/files.ts`, `FileFields`, `FoundBox`), and so is a scheduled job
  (`agents/jobs.ts`, `JobFields`), a program (`agents/programs.ts`, `ProgramFields`) and a log (`agents/logs.ts`, `LogFields`); `EditOwnDialog` changes them. A service is an offer that is watched. "From outside" is the dialog of any other host.

## A server's own page (P5-I3)

`GET /hosts/{id}/server` (`api/server_page.rs`) says who the agent is and how its
disks fill up; it is `null` for a host without an agent. The numbers in the tiles
come from `/hosts/{id}/values`, as for a device.

- `trend::filling` uses the same pace as "full in" of the checks: the last week,
  and the slower of that and the last day. `pace_known` is false for the first two
  days; known and without `full_in_days` means that the disk does not get fuller.
- A disk whose value is half an hour older than the newest one is left out: it is
  gone, and its value is only kept for a week.
- Services and containers come from `/hosts/{id}/values` alone (`servicesOf` and `containersOf` in `web/src/agents/server.ts`),
  with the same half hour.
- The web part is one file for each tab in `web/src/agents/` (`ServerOverview`,
  `DisksTab`, `NetworkTab`, `SystemTab`); see [host-pages.md](host-pages.md). The color
  of a disk is the state of its own check, so levels that people changed count.

## Not here yet

Signed packages: C3. Updating from the
Agents page: C4.
