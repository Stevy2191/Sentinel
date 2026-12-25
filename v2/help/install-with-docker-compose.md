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
- **A DNS name** for Sentinel, such as `monitor.example.org`, if you will
  reach it over HTTPS through a reverse proxy (recommended).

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

## 1. Download

```
mkdir -p ~/sentinel && cd ~/sentinel
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/v2/v2/deploy/compose.yaml
curl -fsSL https://raw.githubusercontent.com/Stevy2191/Sentinel/v2/v2/deploy/example.env -o .env
chmod 600 .env
```

## 2. Settings

Open `.env` in an editor (`nano .env`) and set at least the database
password. To make a good one:

```
openssl rand -hex 32
```

You can also pick your own. Any characters work; if it has a `$`, put the
whole password in single quotes in `.env`.

| Setting | What to put |
| --- | --- |
| `POSTGRES_PASSWORD` | The password you just made. Sentinel and the database use it; you never type it again |
| `SENTINEL_PORT` | `127.0.0.1:3101` when the reverse proxy runs on this machine. `3101` when it runs on another machine (then allow only the proxy to reach port 3101 in your firewall) |
| `TRUSTED_PROXIES` | Your reverse proxy's address, such as `10.20.0.15` |
| `DB_MEMORY` | About half the machine's memory, such as `2GB` |

## 3. First start

```
docker compose up -d
docker compose ps
```

Wait until both lines say **healthy** (about a minute the first time).
Then find the setup code:

```
docker compose logs sentinel | grep setup_code
```

Open Sentinel in a browser (through your reverse proxy, see the next
step, or with an SSH tunnel: `ssh -L 3101:127.0.0.1:3101 you@the-vm`,
then `http://localhost:3101`). Enter the setup code and follow
[First-run setup](first-run-setup.md) to make your admin account.

## 4. Turn on HTTPS

Sentinel serves plain HTTP on port 3101 and leaves HTTPS to a proxy in
front of it. [Running behind a reverse proxy](reverse-proxy.md) has the details
for nginx, Caddy and Traefik.

**Nginx Proxy Manager:** add a **Proxy Host**:

| Field | Value |
| --- | --- |
| Domain Names | `monitor.example.org` |
| Scheme | `http` |
| Forward Hostname / IP | The Sentinel VM's address (or `127.0.0.1` on the same machine) |
| Forward Port | `3101` |
| Block Common Exploits | On |
| SSL tab | Request a new certificate, **Force SSL** and **HTTP/2** on |

Then put Nginx Proxy Manager's address in `TRUSTED_PROXIES` in `.env` and
run `docker compose up -d` again.

## Backups

Sentinel [backs itself up](backups.md) every night, encrypted, on this
machine. Save the backup key now:

```
docker compose exec sentinel /usr/bin/sentinel-server backup-key
```

That does not help when the machine itself is gone, so also back up two things, and keep them apart from the VM:

1. **The secret key.** It unlocks the passwords Sentinel stores (for
   example website sign-ins). A database backup without it cannot be
   fully restored. It never changes, so one copy is enough:

   ```
   docker run --rm -v sentinel_sentinel-secrets:/s:ro -v "$PWD":/b alpine \
     tar czf /b/sentinel-secrets.tgz -C /s .
   ```

2. **The database**, for example every night from cron:

   ```
   cd ~/sentinel && docker compose exec -T db pg_dump -U sentinel -Fc sentinel > sentinel-$(date +%F).dump
   ```

   A warning about circular foreign keys is normal.

**To restore** onto a new machine: download and set up `.env` as in steps
1 and 2 (a new database password is fine), then:

```
docker compose up -d db
docker compose exec -T db psql -U sentinel -d sentinel -c "SELECT timescaledb_pre_restore();"
docker compose exec -T db pg_restore -U sentinel -d sentinel --no-owner < sentinel-DATE.dump
docker compose exec -T db psql -U sentinel -d sentinel -c "SELECT timescaledb_post_restore();"
docker compose create sentinel
docker run --rm -v sentinel_sentinel-secrets:/s -v "$PWD":/b alpine \
  sh -c 'tar xzf /b/sentinel-secrets.tgz -C /s && chown -R 65532:65532 /s'
docker compose up -d
```

## Updates

```
cd ~/sentinel
docker compose exec -T db pg_dump -U sentinel -Fc sentinel > before-update.dump
docker compose pull
docker compose up -d
```

Sentinel upgrades its database by itself when it starts. An upgraded
database cannot go back to an older Sentinel, which is why you take the
backup first.

Pages that were open during the update say **Sentinel was updated. Reload**
(see [Lists and live updates](lists-and-live-updates.md#when-sentinel-was-updated)).

## Removing Sentinel

- `docker compose down` stops it and keeps all data.
- `docker compose down -v` stops it and **deletes** the database and the
  secret key for good.

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `set POSTGRES_PASSWORD in .env` | `.env` is missing or the password is empty: see step 2 |
| `sentinel` stays **starting** or **unhealthy** | `docker compose logs sentinel` shows why; most often the database is still starting, so wait a minute |
| No setup code in the logs | Run `docker compose exec sentinel /usr/bin/sentinel-server setup-code`. If it says an account exists, someone already made it: sign in |
| The page loads but sign-in says the request came from another site | The proxy does not pass the `Host` header: see [Running behind a reverse proxy](reverse-proxy.md) |
| Ping checks fail with a permission error | Keep the `sysctls` lines in `compose.yaml`; they let Sentinel ping without root |
| Every visitor shows the proxy's address in the audit log | Put the proxy's address in `TRUSTED_PROXIES` |

The container runs as a non-root user with a read-only file system and no
extra privileges. Only Sentinel can reach the database; it has no port of
its own.
