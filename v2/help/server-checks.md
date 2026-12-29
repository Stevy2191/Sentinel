# What Sentinel checks on a server

A server with the [agent](install-the-agent.md) gets its checks by itself, with its
first report. You can change or delete each one, and add more.

## The checks it starts with

| Check | When it is a problem |
| --- | --- |
| Agent reports | Critical when nothing came for 90 seconds or longer. Everything below waits for it, so a silent server is one problem. When someone stopped the agent, the problem says that and not that the server is down |
| CPU | Warning at 90 %, critical at 98 %, for 15 minutes |
| Memory | Warning at 90 %, critical at 97 %, for 10 minutes. What the system keeps only to be faster does not count |
| Storage, one for each file system | Warning at 85 %, critical at 95 %. Also when it will be full in 7 days (warning) or 2 days (critical) at the pace of the last week |
| File count, one for each file system (Linux) | How much of the largest possible number of files (inodes) is used. Warning at 90 %, critical at 97 %. A disk full of tiny files has space left and still takes no new file |
| RAID, one for each array or ZFS pool (Linux) | Critical when it is degraded or failed, warning while it is rebuilding. See [below](#raid-and-zfs) |
| Disk health, one for each disk (Linux) | Critical when a disk says that it fails, warning for bad sectors, a worn SSD or too much heat. See [below](#disk-health) |
| Services | Warning when something that should run does not. It names each one and says why, if the system knows |
| Restarted | Information for 15 minutes after the server started again. Nobody gets a message unless you change your alerts |
| Clock | Warning when it is 30 seconds off, critical at 4 minutes. Sign-ins begin to fail at 5 |

When CPU or memory is a problem, the check and the alert also name the five programs that use
the most, for example `Using the most: ffmpeg (container media) 61 %, postgres 12 %`. Programs with the
same name count together. The agent looks only while CPU or memory is above 70 %, and it
sends names, never command lines, because those can have passwords in them. The name of a
container is there when [Docker](docker.md) is turned on for the agent.

Disks that come and go, such as USB sticks and network shares, are left out.

## Change when it warns

Open the check, choose **Edit** and fill in **When it is a problem**. For many servers
at once, use a [folder or a rule](thresholds-and-settings.md).

A check that you delete does not come back by itself.

## Watch more

**Services**, then **Everything it reports** on the server's page has everything the agent reports: swap or page file, load (Linux), how
busy each disk is, network traffic and errors, processes. **Watch** adds a check.

To add a check of your own, choose **Services** on the server's page and then **Add a check**.
It can watch a [file or folder](files-and-folders.md), a [scheduled job](scheduled-jobs.md),
a [program](programs.md), a [log file](log-files.md),
one service of the system, or whatever [a script of yours](own-scripts.md) says.

## Updates that wait

On Linux, the agent looks once an hour which updates the server would install.
**Everything it reports** shows how many there are, which ones close a security hole, and whether the server needs a restart.
It only looks: Sentinel installs nothing.

The server itself has to ask for new updates now and then, as most do by themselves. **The server last asked for
updates** says how long ago that was. If it is more than a few days, 0 updates may not be true.

Arch is different: there the agent asks for the list of updates by itself, twice a day. Arch and openSUSE Tumbleweed do not say which updates close a security hole, so
that number is missing for them.

## Services of the system

**Services** is one check for all programs that Linux or Windows starts by itself. It warns about:

- one that failed, or that ends and is started again and again;
- one that should always run and is stopped.

It leaves out what runs only now and then, such as a job at the start of the
server, or an updater that looks and stops again. On Linux it also leaves out a service
that stopped by itself and is started when something needs it, such as `snapd` on an
Ubuntu server without snaps. Its state is then **Ended**.

For one that matters most, choose **Everything it reports** on the server's page and **Watch** beside
its name. That check is critical when the service does not run.

### Turn off one you do not care about

Open **System services** on the server's page. Every service has a switch under
**Monitor**, and all are on at first. Turn off the one you do not want to hear of. Its
warning ends within a minute, and the service stays in the list in gray, below the others.
**Undo** or the switch brings it back.

**Turn off on 12 other servers too** does the same on every server that has the service
now and that you may change. It asks nothing more, and **Undo** takes back all of it. A
server that you add later starts with everything on.

A service that you chose **Watch** for says **Own check** instead of a switch. To hear
nothing of it, delete that check first. Without the check **Services** there are no switches.

### Or settle it on the server

On Windows, open **Services**, and start the service. If it should not run, set its
**Startup type** to **Manual**.

On Linux:

| What you type | What it does |
| --- | --- |
| `sudo systemctl start NAME` | Starts it |
| `sudo systemctl disable NAME` | It does not start by itself any more, so it may be stopped |
| `sudo systemctl reset-failed NAME` | Forgets an old failure |

`systemctl status NAME` shows why it failed.

A server that had its agent before this check existed gets it as an offer: it is
marked **New** under **Everything it reports**.

## Containers

They are read when you [turn that on](docker.md).

## RAID and ZFS

The disks of a RAID or a ZFS pool work together, so that one of them may break without a loss.
**Disks** on the server's page shows how each is:

| State | Means |
| --- | --- |
| Healthy | All its disks work. It may be busy with its regular check |
| Rebuilding | A new disk is being filled. Until that is done, one more broken disk can lose everything |
| Degraded | A disk is missing or broken. Replace it soon |
| Failed | It does not work any more |

`cat /proc/mdstat` or `zpool status` on the server shows which disk it is.

RAID that a controller card does by itself is not seen, nor is that of Windows. In an LXC
container there is no such check: its host has it.

## Disk health

Disks watch themselves (S.M.A.R.T.). On Linux the agent asks each one once an hour, and **Disks** on the
server's page shows what it says. Click the arrow beside a disk for its serial number and more.

| Health | Means | Check |
| --- | --- | --- |
| Healthy | Nothing points to trouble | OK |
| Hot | A hard disk at 60 °C or more, an SSD at 70 °C, or an NVMe drive that says so | Warning |
| Worn | An SSD used up 90 % or more of what its maker promises | Warning |
| Bad sectors | A hard disk could not read parts of itself, or replaced some. Such disks fail more often | Warning |
| Failing | The disk says that it fails. Copy what matters and replace it | Critical |
| Unknown | It could not be read for a day | Unknown |

**Healthy is no promise.** Many disks break without a warning, so keep your backups.

A few replaced sectors may stay the same for years. If you know about them, acknowledge the problem.

- **A disk that sleeps is not woken.** The page then shows what it said the last time.
- **It needs smartmontools** 7.0 or newer on the server. Proxmox has it. Elsewhere, install the package
  `smartmontools`, for example with `sudo apt install smartmontools`. The page says when it is missing.
- **Virtual machines and containers** have no real disks. Install the agent on the machine that holds them, for
  example on the Proxmox server itself.
- **Left out** are disks on USB, because they come and go, and disks behind a RAID controller that hides them.
- **For levels of your own**, choose **Everything it reports** and watch **Disk temperature** or **Disk wear**.
- **To turn it off**, run `sudo systemctl mask --now sentinel-agent-disks.timer` on the server.

Only root may ask a disk. So a small service of its own does that, and the agent itself still has no such rights.

## Open ports

**System services** on the server's page lists the ports on which a program waits for
others, with the program where the server says so.

| State | Means |
| --- | --- |
| Open to the network | Other computers can reach it, unless a firewall is in the way |
| This server only | Only programs on the server itself can reach it |

Left out are ports that the server hands out for a moment (from 32768 to 60999 on most Linux
servers, from 49152 on Windows), and on Linux what a signed-in person started. WireGuard's
usual port, 51820, is listed.

No port is checked by itself. To watch one, choose **Everything it reports** and **Watch**
beside it. That check is critical when nothing listens on the port any more. To know
whether it can be reached from outside, add a [port check](ping-and-port-checks.md) too.

## When a disk is added or removed

- **A new one** is marked **New** under **Everything it reports**. Watch it, or ignore it.
- **One that is gone** closes its problem, and "Agent reports" warns that it is not
  there any more. Delete its check, or leave it for when the disk is back.

## A server that is also read over SNMP

Both can stay. What is checked over SNMP already gets no second check, so one full disk
is one problem. The agent adds only what is missing. To let the agent take over, delete the
SNMP check, then choose **Watch** under **All data**. With both, the agent's has
"(agent)" behind its name.
