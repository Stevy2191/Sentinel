# Install the agent on a Linux server

The agent is a small program on the server itself. It tells Sentinel how the
server is, about every 30 seconds. It opens no port, and it does not run as root.

## What you need

- A 64-bit Linux with **systemd**: Debian, Ubuntu, Proxmox VE, Raspberry Pi OS
  (64-bit), Red Hat, Rocky, AlmaLinux, Oracle, Fedora, openSUSE, SUSE or Arch.
- The server reaches Sentinel by **https**. See
  [Running behind a reverse proxy](reverse-proxy.md).
- A command from Sentinel, with an install token in it. It works for 24 hours.

## Install it

In Sentinel open **Hosts > Add host > Server** and choose **Show the command**. Copy it
and run it on the server:

```
curl -fsS https://sentinel.example.org/install.sh | sudo sh -s -- --token snta_...
```

Does it say that `curl` or `sudo` is not found? Debian and Proxmox VE may not have them.
Sign in as root and use `wget` instead; the page shows this line too:

```
wget -qO- https://sentinel.example.org/install.sh | sh -s -- --token snta_...
```

It downloads the agent from your Sentinel, not from the internet, installs it as
a package and starts it. At the end it says whether the server reports.

Behind a proxy, add `--proxy http://proxy.example.org:3128`.

Its first checks are there about a minute later. See
[What Sentinel checks on a server](server-checks.md).

## Does it work?

On the server:

```
sudo sentinel-agent status
```

| It says | What to do |
| --- | --- |
| its name is not known here | Check the address, and DNS on this server |
| nothing listens at that address and port | Is Sentinel running, and is the port right? |
| it did not answer in time | A firewall is probably in the way. The server needs to reach Sentinel's address, usually port 443 |
| this host does not know who issued its certificate | Add your own certificate authority to this server: on Debian and Ubuntu put it in `/usr/local/share/ca-certificates/` as a `.crt` file and run `update-ca-certificates`; on Red Hat in `/etc/pki/ca-trust/source/anchors/`, then `update-ca-trust`. Then restart the agent |
| its certificate is not valid yet, or has expired | Check this server's clock first, then the certificate |
| what answers at this address is not Sentinel | The address leads somewhere else, such as a sign-in page before Sentinel |
| an administrator has to approve this host | The token was used before or has ended, or a host like this one exists. Approve it under [Hosts > Agents](agents.md) |
| this agent was revoked | Install it again with a new token |
| does not run | `sudo systemctl restart sentinel-agent`, and look in the log |

The log: `journalctl -u sentinel-agent`.

## Update it

Run the same command again, without the token:

```
curl -fsS https://sentinel.example.org/install.sh | sudo sh
```

## Remove it

| System | Command |
| --- | --- |
| Debian, Ubuntu, Proxmox VE | `sudo apt purge sentinel-agent` |
| Red Hat and relatives | `sudo dnf remove sentinel-agent` |
| openSUSE, SUSE | `sudo zypper remove sentinel-agent` |
| Others | `sudo systemctl disable --now sentinel-agent`, then delete `/usr/bin/sentinel-agent` and `/etc/systemd/system/sentinel-agent.service` |

The host and its history stay in Sentinel until you delete them there.

## Where its files are

| Path | What |
| --- | --- |
| `/etc/sentinel-agent/agent.toml` | The address of Sentinel, and a proxy |
| `/var/lib/sentinel-agent/` | Its private key, and reports that wait while Sentinel is away (at most 24 hours and 200 MB) |

Do not copy these files to another server, and clone a virtual machine before you
install the agent. Sentinel notices two servers with one key and has
both [make a new key](agents.md).
