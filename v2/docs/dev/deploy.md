# Image and Docker Compose deploy (developer notes, G2)

| File | What |
| --- | --- |
| `Dockerfile` | Five stages: web (`npm ci && npm run build`, with `help/`), server (`cargo build --release --locked -p sentinel-server`, `SQLX_OFFLINE`), pg (`pg_dump` and `pg_restore` with their libraries, from the PostgreSQL image), agent (the Linux agent for both processors, as packages; [agent.md](agent.md)), runtime `gcr.io/distroless/cc-debian12:nonroot` |
| `.dockerignore` | Keeps `target/`, `node_modules`, docs and any `.env` or key out of the build context |
| `deploy/compose.yaml` | `db` (TimescaleDB 2.30.1-pg16, no published port) and `sentinel` |
| `deploy/example.env` | The settings people copy to `.env` |
| `.github/workflows/v2-image.yml` | Builds the image and starts it with Compose until healthy; on a push to `main`, publishes it as `ghcr.io/stevy2191/sentinel:edge` and `:sha-<commit>` |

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

Building behind a TLS-inspecting proxy (like the build sandbox) needs the
proxy's CA in both build stages (`NODE_EXTRA_CA_CERTS`,
`CARGO_HTTP_CAINFO`); keep that in a local copy of the Dockerfile, not in
the committed one.
