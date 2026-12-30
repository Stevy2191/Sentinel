# Image and Docker Compose deploy (developer notes, G2)

| File | What |
| --- | --- |
| `Dockerfile` | Five stages: web (`npm ci && npm run build`, with `help/`), server (`cargo build --release --locked -p sentinel-server`, `SQLX_OFFLINE`), pg (`pg_dump` and `pg_restore` with their libraries, from the PostgreSQL image), agent (the Linux agent for both processors, as packages; [agent.md](agent.md)), runtime `gcr.io/distroless/cc-debian12:nonroot` |
| `.dockerignore` | Keeps `target/`, `node_modules`, docs and any `.env` or key out of the build context |
| `deploy/compose.yaml` | `db` (TimescaleDB 2.30.1-pg16, no published port) and `sentinel` |
| `deploy/example.env` | The settings people copy to `.env` |
| `deploy/setup.sh` | Asks how Sentinel is reached (own proxy, Caddy, only http), writes `.env` and starts it. For Caddy it writes `compose.override.yaml` and `Caddyfile`, with a first line by which it knows them as its own; files of others it sets aside only after a yes |
| `deploy/update.sh` | Updates Sentinel for the button on the page About; `setup.sh --updates on` installs it as a service (see `updates.md`). `scripts/try-update.sh` tries it |
| `scripts/try-setup.sh` | Runs `setup.sh` with every choice against a real Docker; `.github/workflows/v2-setup.yml` does so on changes |
| `.github/workflows/v2-image.yml` | Builds the image and starts it with Compose until healthy; on a push to `main`, publishes it as `ghcr.io/stevy2191/sentinel:edge` and `:sha-<commit>`, once all tests of that commit passed (see [Publishing](#publishing)) |

The image is about 115 MB: the server binary, the built web UI in
`/usr/share/sentinel/web` with the agent's packages in `agent/`, PostgreSQL's
programs in `/usr/lib/sentinel/pg`, and `/var/lib/sentinel/secrets` and
`/var/lib/sentinel/backups`, both owned by the non-root user 65532 (a named volume copies that ownership on first use).
There is no shell or curl in it, so the health check is the server's own
`sentinel-server healthcheck` command (GET `/health` on the listen
address, 5 s timeout).

Hardening in `compose.yaml`: `read_only: true` with a 64 MB `/tmp` tmpfs,
`cap_drop: [ALL]`, `no-new-privileges`, and the namespaced sysctl
`net.ipv4.ping_group_range` so ICMP checks use unprivileged datagram
sockets instead of `CAP_NET_RAW`. The database has no published port.
Base images are pinned by tag in the `Dockerfile` `ARG`s and
`compose.yaml`; bump them together after the image job passes.

Sentinel's own backups: [backups.md](backups.md). By hand: `pg_dump -Fc` of the database plus a tarball of the secrets
volume; restore runs between `timescaledb_pre_restore()` and
`timescaledb_post_restore()`. Both were tried end to end (wipe, restore,
same key id, data back). The user guide is `help/install-with-docker-compose.md`.

With Caddy, `setup.sh` takes `Strict-Transport-Security` out of the answers: a
browser that trusted the certificate once would otherwise refuse the address for
a year when the certificate is lost or HTTPS is turned off. Sentinel sees a proxy
on the same machine as an address of the Compose network, never as `127.0.0.1`,
so the script asks Docker for that network.

## Publishing

Installs run `edge`, so it only moves to an image whose commit passed everything:

1. The job "image" builds it, tries it, and puts it in the registry as `candidate`,
   which no install takes. The job "windows" tries the agent's installer.
2. The job "publish" waits for `v2.yml` of the same commit, and for `v2-agent.yml` if
   it ran (`scripts/wait-for-tests.sh`). Then it gives the candidate the names `edge`
   and `sha-<commit>`. Nothing is built again. On `main` a newer merge does not stop
   the tests of an older one, since the image of that one waits for them.
3. When a test failed, nothing is published and installs keep what they have; the next
   merge that passes brings both changes. Was it the test and not the change? Run the
   failed jobs of `v2.yml` again, then the job "publish". It refuses to go back to an
   older commit than the published one.

`v2-setup.yml` is not waited for: it tries `setup.sh` with the image that is out already.

## Other notes

Building behind a TLS-inspecting proxy (like the build sandbox) needs the
proxy's CA in both build stages (`NODE_EXTRA_CA_CERTS`,
`CARGO_HTTP_CAINFO`); keep that in a local copy of the Dockerfile, not in
the committed one.
