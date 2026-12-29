# Install the agent on a server

The agent is a small program on the server itself. It tells Sentinel how the
server is, about every 30 seconds. It opens no port, and it does not run as
root or as the Windows system account.

## What you need

- **Windows:** 64-bit Windows Server 2016 or newer, or Windows 10 or newer.
- **Linux:** 64-bit, with **systemd**: Debian, Ubuntu, Proxmox VE, Raspberry Pi OS
  (64-bit), Red Hat, Rocky, AlmaLinux, Oracle, Fedora, openSUSE, SUSE or Arch.
- The server reaches Sentinel by **https**. See
  [Running behind a reverse proxy](reverse-proxy.md).
- A command from Sentinel, with an install token in it. It works for 24 hours.

## Install it on Linux

In Sentinel open **Hosts > Add host > Server** and choose **Show the command**. Copy it
and run it on the server:

```
curl -fsS https://sentinel.example.org/install.sh | sudo sh -s -- --token snta_...
```

Signed in as root, as on Proxmox VE? Choose **Without sudo** above the command. Proxmox VE
and Debian may not have `sudo` at all. Leave it out of the other commands in this article too.

Does it say that `curl` is not found? Open the line below the command: it has the same
command with `wget`.

Behind a proxy, add `--proxy http://proxy.example.org:3128`.

## A server that is in Sentinel already

With the command above, the agent joins its host by itself when the name and the address of
the host are those of the server. `Files 01` and `files-01` are one name. When only one of
the two is the same, Sentinel asks whether it is the same server.

To be sure, open the page of the host and choose **More > Install the agent**. The command from there belongs to
that host. It keeps its history, checks and settings, and the agent adds only the
[checks that are missing](server-checks.md).

Is it there twice, because you used the other command? Delete the new one, and run the
command from the page of the old one.

## Install it on Windows

The page has a tab for **Windows**. On the server, right-click **PowerShell**, choose
**Run as administrator**, and paste the command:

```
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'; & ([scriptblock]::Create((irm https://sentinel.example.org/install.ps1))) -Token snta_...
```

Without a word about a proxy the agent uses the one that Windows is set to. For another,
add `-Proxy http://proxy.example.org:3128`.

For many servers at once see [Install the agent with Group Policy](agent-group-policy.md).

### With the installer file

Your Sentinel has it at `https://sentinel.example.org/agent/sentinel-agent_amd64.msi`, for
software such as Intune or PDQ. It asks nothing:

```
msiexec /i sentinel-agent_amd64.msi /qn SERVER=https://sentinel.example.org TOKEN=snta_...
```

`PROXY=http://proxy.example.org:3128` can be added. The file is not signed yet, so Windows
may warn when someone opens it by hand after a download; the command above does not.

## The agent of Sentinel 1 is there too

Both have the same name. The command gives the old one another, and it goes on beside the
new one, so that your old Sentinel stays up to date until you are done with it:
`sentinel-v1-agent` on Linux, `SentinelV1Agent` on Windows. The installer file for Windows
does not do that on its own: there, use the command.

Do not use the old Sentinel's install command on that server again: it puts the old agent
back in the place of the new one. If that happened, run the new command once more.

No longer need the old one?

- **Linux:** `sudo systemctl disable --now sentinel-v1-agent`, then delete
  `/usr/local/bin/sentinel-v1-agent`, `/etc/systemd/system/sentinel-v1-agent.service`
  and `/etc/sentinel/agent.conf`.
- **Windows:** `Stop-Service SentinelV1Agent; sc.exe delete SentinelV1Agent`, then delete
  the folder `C:\Program Files\SentinelAgent`.

Delete the server in the old Sentinel too, or it is shown as down there.

## What happens

The agent comes from your Sentinel, not from the internet. It is installed as a
package, and a service starts it with the system. At the end the command says whether
the server reports.

Its first checks are there about a minute later. See
[What Sentinel checks on a server](server-checks.md).

## Does it work?

On a Linux server:

```
sudo sentinel-agent status
```

On Windows, in a PowerShell that was opened as an administrator:

```
& 'C:\Program Files\Sentinel Agent\sentinel-agent.exe' status
```

| It says | What to do |
| --- | --- |
| its name is not known here | Check the address, and DNS on this server |
| nothing listens at that address and port | Is Sentinel running, and is the port right? |
| it did not answer in time | A firewall is probably in the way. The server needs to reach Sentinel's address, usually port 443 |
| this host does not know who issued its certificate | Add your own certificate authority to this server: on Debian and Ubuntu put it in `/usr/local/share/ca-certificates/` as a `.crt` file and run `update-ca-certificates`; on Red Hat in `/etc/pki/ca-trust/source/anchors/`, then `update-ca-trust`; on Windows import it into **Trusted Root Certification Authorities** of the **computer**. Then restart the agent |
| its certificate is not valid yet, or has expired | Check this server's clock first, then the certificate |
| what answers at this address is not Sentinel | The address leads somewhere else, such as a sign-in page before Sentinel |
| open Hosts > Agents in Sentinel, and approve this server there | Nothing is wrong. The next line says why it waits: mostly because a host with this name is there already. Approve it under [Hosts > Agents](agents.md), and choose that host if it is the same server |
| this agent was removed | Install it again with a new token |
| does not run | Linux: `sudo systemctl restart sentinel-agent`. Windows: `Restart-Service SentinelAgent`. Then look in the log |

The log: `journalctl -u sentinel-agent` on Linux,
`C:\ProgramData\Sentinel Agent\state\agent.log` on Windows.

## Update it

Sentinel does it: see [Update the agents](agents.md#update-the-agents). An agent that was
installed before it could do that needs the command once more. Run the same command again, without the token:

```
curl -fsS https://sentinel.example.org/install.sh | sudo sh
```

On Windows it is the same: the command from above, without `-Token` and what follows.

## Remove it

| System | Command |
| --- | --- |
| Debian, Ubuntu, Proxmox VE | `sudo apt purge sentinel-agent` |
| Red Hat and relatives | `sudo dnf remove sentinel-agent` |
| openSUSE, SUSE | `sudo zypper remove sentinel-agent` |
| Windows | **Settings > Apps**, or **Programs and Features**: Sentinel Agent. Then delete the folders `C:\Program Files\Sentinel Agent` and `C:\ProgramData\Sentinel Agent` if you do not want to install it again |
| Other Linux | `sudo systemctl disable --now sentinel-agent-update.path sentinel-agent-packages.timer sentinel-agent-disks.timer sentinel-agent`, then delete `/usr/bin/sentinel-agent`, `/usr/libexec/sentinel-agent` and everything named `sentinel-agent*` in `/etc/systemd/system` |

In Sentinel, open the host and choose **More > Remove the agent**: its checks go, and the host
and its history stay. That window, and the one that deletes a host, show the right command
for the server.

## Where its files are

| Path | What |
| --- | --- |
| `/etc/sentinel-agent/agent.toml` | The address of Sentinel, and a proxy |
| `/var/lib/sentinel-agent/` | Its private key, and reports that wait while Sentinel is away (at most 24 hours and 200 MB) |
| `C:\ProgramData\Sentinel Agent\` | Both of these on Windows. Only administrators and the agent can open it |

Do not copy these files to another server. You can clone a virtual machine with the
agent in it: the original goes on, and the clone [waits for your approval](agents.md).
A cloned container looks the same as its original, so there both wait.
