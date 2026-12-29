# Install with Docker Compose

This guide installs Sentinel and its database on one Linux machine with
Docker Compose. It takes about 15 minutes. You need to be able to type
commands on the machine (over SSH or its console).

## What you need

| To try it (a few hundred checks) | For 300 hosts and 20,000 checks |
| --- | --- |
| 64-bit Linux (Debian 12, Ubuntu 24.04 or similar) | The same |
| 2 vCPU, 4 GB RAM | 4 vCPU, 8 GB RAM |
| 20 GB disk | 100 GB disk |

- **Docker Engine with the Compose plugin.** Follow Docker's own guide for
  your system: [docs.docker.com/engine/install](https://docs.docker.com/engine/install/).
  Check it works with `docker compose version`.
- **Internet access** from the machine, to download Sentinel.
- **A DNS name** for Sentinel, such as `monitor.example.org`, if you want
  HTTPS (recommended; without it no agents can be installed on servers).

## Proxmox VM

On Proxmox, give Sentinel its own virtual machine:

1. Download the Debian 12 or Ubuntu Server 24.04 ISO to a storage
   (**Datacenter > your storage > ISO Images > Download from URL**).
2. **Create VM**: 2 cores (CPU type `host`), 4096 MB memory, a 20 GB disk
   (VirtIO SCSI, with **Discard** on if the storage is thin), a VirtIO
   network card on your server network. Turn on the **QEMU Guest Agent**.
3. Install the system from the ISO with SSH enabled, then
   `sudo apt install qemu-guest-agent` and reboot.
4. Give the VM a fixed address (a DHCP reservation is fine) and a DNS name.
5. Install Docker as in [What you need](#what-you-need).

An **LXC container** works too, if you prefer: create it unprivileged from
the Debian 12 template, and under **Options > Features** turn on
**nesting** and **keyctl** (Docker needs both). A VM keeps Docker apart
from the Proxmox host and is the simpler choice.

## 1. Run the setup script

```
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/setup.sh
sh setup.sh
```

Does it say that Docker does not answer? Then put `sudo` before `sh`.

It asks **where to install** first. It shows the folder you are in, and Enter
takes that one (in your home folder: a new folder `sentinel` in it). You can also type another, such as
`/srv/docker/sentinel`; the script makes it if it is not there. If only root
may write there, it offers to make the folder yours.

Then it asks how people and servers will reach Sentinel:

| Choice | When | What you get |
| --- | --- | --- |
| **1. Your own proxy** | You have Nginx Proxy Manager, Traefik, Caddy or another one | HTTPS from your proxy. See [Your own proxy](#your-own-proxy) |
| **2. Caddy, next to Sentinel** | You have no proxy, or Sentinel stays inside your network | HTTPS with a certificate that Caddy makes itself. See [Trust the certificate of Caddy](#trust-the-certificate-of-caddy) |
| **3. Only http** | A quick look | Nothing is encrypted, passwords included, and **no agents**: they only speak HTTPS |

The script makes a database password, gives
the database half of the machine's memory, and starts Sentinel. At the end it
shows the address and the **setup code**.

Open the address in a browser, enter the setup code and follow
[First-run setup](first-run-setup.md) to make your admin account.

**To choose something else later**, run it again. Your password, other
settings and data stay. If you filled in **External URL** under
**Admin > Settings**, change it to the new address.

**To move it to another folder**, move `.env`, `compose.yaml` and the other files
there, then run the script in the new folder. The database is not in the folder
and stays where it is.

Without questions, for example from another script:
`sh setup.sh --dir /srv/docker/sentinel --https caddy --name monitor.example.org` (see `sh setup.sh --help`).

## 2. Finish HTTPS

### Your own proxy

Let it pass your name on to the address that the script shows.
[Running behind a reverse proxy](reverse-proxy.md) has the details for nginx,
Caddy and Traefik.

**Nginx Proxy Manager:** add a **Proxy Host**:

| Field | Value |
| --- | --- |
| Domain Names | `monitor.example.org` |
| Scheme | `http` |
| Forward Hostname / IP | The address that the script shows |
| Forward Port | `3101` |
| Block Common Exploits | On |
| SSL tab | Request a new certificate, **Force SSL** and **HTTP/2** on |

Is the proxy in a container or on another machine? Then port 3101 is open to
your network: let only the proxy reach it. `ufw` does not hold back the ports
of Docker; use the firewall of your network or of the virtual machine.

### Trust the certificate of Caddy

Nobody knows the certificate that Caddy makes, so browsers warn and agents do
not install. That ends on each computer and server that trusts
`sentinel-ca.crt` from the folder of Sentinel. Copy the file there (it is not secret), and run
as an administrator or as root:

| System | Command |
| --- | --- |
| Windows | `certutil -addstore -f Root sentinel-ca.crt` |
| Debian, Ubuntu, Proxmox VE | `cp sentinel-ca.crt /usr/local/share/ca-certificates/ && update-ca-certificates` |
| Red Hat and relatives | `cp sentinel-ca.crt /etc/pki/ca-trust/source/anchors/ && update-ca-trust` |

- **Many Windows computers:** with Group Policy, import it under **Computer
  Configuration > Policies > Windows Settings > Security Settings > Public Key
  Policies > Trusted Root Certification Authorities**.
- **Do it before you install an agent.** On a server where the agent runs
  already, restart the agent afterward.
- Caddy renews its certificates by itself; `sentinel-ca.crt` stays good for
  about ten years. It is in the volume `sentinel_caddy-data`: if that is
  deleted, Caddy makes a new one and every computer has to trust it again.
- Does your organization have its own certificate authority? Its computers
  trust that already, so a proxy with a certificate from there saves this step.

## Settings

They are in `.env` in the folder of Sentinel. After a change, run `docker compose up -d` there.

| Setting | What it is |
| --- | --- |
| `POSTGRES_PASSWORD` | The password of the database. Do not change it after the first start: the database keeps the first one |
| `SENTINEL_PORT` | Where Sentinel listens: `127.0.0.1:3101` for this machine only, `3101` for the network |
| `TRUSTED_PROXIES` | The proxies that Sentinel believes: an address such as `10.20.0.15`, or the Docker network when the proxy runs on this machine |
| `DB_MEMORY` | Memory for the database, such as `2GB`. It counts at the first start only |

## Without the script

```
mkdir sentinel && cd sentinel
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/compose.yaml
curl -fsSL https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/example.env -o .env
chmod 600 .env
```

Set the [settings](#settings) in `.env` (`openssl rand -hex 32` makes a good
password; if yours has a `$`, put it in single quotes), then:

```
docker compose up -d
docker compose logs sentinel | grep setup_code
```

## Backups

Sentinel [backs itself up](backups.md) every night, encrypted, on this
machine. Save the backup key now:

```
docker compose exec sentinel /usr/bin/sentinel-server backup-key
```

The machine itself can go, so keep a copy of the newest backup somewhere
else. The key and one backup are all it takes: see
[The server is gone](restore.md#the-server-is-gone).

## Updates

Administrators can update Sentinel under **Help > About**, once
[that is set up](about-sentinel.md#update-from-this-page). By hand, in the folder of Sentinel:

```
docker compose pull
docker compose up -d
```

Sentinel upgrades its database by itself when it starts, and makes a
[backup](backups.md) right before. An upgraded database cannot go back to an
older Sentinel; that backup can: see
[Go back to the version before an update](restore.md#go-back-to-the-version-before-an-update).

**Admin > System health** then shows the new build and its day under the title.

Pages that were open during the update say **Sentinel was updated. Reload**
(see [Lists and live updates](lists-and-live-updates.md#when-sentinel-was-updated)).

## Removing Sentinel

- `docker compose down` stops it and keeps all data.
- `docker compose down -v` stops it and **deletes** the database and the
  secret key for good.

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `set POSTGRES_PASSWORD in .env` | `.env` is missing or the password is empty: run the setup script again |
| `Sentinel has a database on this machine already` | Sentinel is in another folder. Run the script in that folder, or add `--dir` and the folder |
| `Another program uses port 443` | A web server or proxy runs on this machine. Choose your own proxy, and let that one pass Sentinel on |
| The browser warns about the certificate | See [Trust the certificate of Caddy](#trust-the-certificate-of-caddy) |
| `sentinel` stays **starting** or **unhealthy** | `docker compose logs sentinel` shows why; most often the database is still starting, so wait a minute |
| No setup code in the logs | Run `docker compose exec sentinel /usr/bin/sentinel-server setup-code`. If it says an account exists, someone already made it: sign in |
| The page loads but sign-in says the request came from another site | The proxy does not pass the `Host` header: see [Running behind a reverse proxy](reverse-proxy.md) |
| Ping checks fail with a permission error | Keep the `sysctls` lines in `compose.yaml`; they let Sentinel ping without root |
| Every visitor shows the proxy's address in the audit log | Run the setup script again and choose where the proxy is |

The container runs as a non-root user with a read-only file system and no
extra privileges. Only Sentinel can reach the database; it has no port of
its own.
