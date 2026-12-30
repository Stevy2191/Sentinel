# Sentinel 2 server image: the server binary and the built web interface,
# on a distroless base, running as a non-root user. Build from v2/:
#   docker build -t sentinel:dev .
# Deploy with deploy/compose.yaml; see help/install-with-docker-compose.md.

# Pinned base images (update together, after the CI build passes).
ARG RUST_IMAGE=rust:1.100-slim-bookworm
ARG NODE_IMAGE=node:22.21-alpine3.22
ARG PG_IMAGE=postgres:16.16-bookworm
ARG PYTHON_IMAGE=python:3.14-slim-bookworm
ARG NFPM_IMAGE=goreleaser/nfpm:v2.49.2
ARG WIXL_IMAGE=ubuntu:24.04
ARG RUNTIME_IMAGE=gcr.io/distroless/cc-debian12:nonroot

# --- Web interface ---
FROM ${NODE_IMAGE} AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
COPY help/ /src/help/
RUN npm run build

# --- Server ---
FROM ${RUST_IMAGE} AS server
WORKDIR /src
# The toolchain is the image's; build from the committed query data.
ENV SQLX_OFFLINE=true CARGO_TERM_COLOR=never
COPY Cargo.toml Cargo.lock ./
COPY .sqlx/ .sqlx/
COPY crates/ crates/
COPY migrations/ migrations/
# AI assistants read the Help articles (crates/sentinel-server/build.rs).
COPY help/ help/
COPY spikes/ spikes/
RUN cargo build --release --locked -p sentinel-server \
 && mkdir -p /out/secrets /out/backups \
 && mkdir -p /out/bin \
 && cp target/release/sentinel-server /out/bin/ \
 && ln -s sentinel-server /out/bin/sentinel

# --- The agent, as packages that this image hands out. Zig is the C compiler
# and linker for all three; on Linux the program needs no libraries of the
# system.
FROM ${NFPM_IMAGE} AS nfpm
FROM ${PYTHON_IMAGE} AS zig
RUN pip install --no-cache-dir --target /opt/zig ziglang==0.17.1 cargo-zigbuild==0.25.1
FROM ${RUST_IMAGE} AS agent
RUN rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-pc-windows-gnu
COPY --from=nfpm /usr/bin/nfpm /usr/bin/nfpm
COPY --from=zig /opt/zig /opt/zig
WORKDIR /src
ENV PATH=/opt/zig/bin:/opt/zig/ziglang:$PATH CARGO_TERM_COLOR=never
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY spikes/ spikes/
COPY scripts/package-agent.sh scripts/
# Windows apart: in one command cargo gives every target the features of all, and
# what Windows does for TLS would need OpenSSL on Linux.
RUN cargo zigbuild --release --locked -p sentinel-agent \
      --target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl \
 && cargo zigbuild --release --locked -p sentinel-agent --target x86_64-pc-windows-gnu

# wixl makes the installer for Windows. The one of Debian 12 is too old: it does
# not find the program.
FROM ${WIXL_IMAGE} AS msi
RUN apt-get update && apt-get install -y --no-install-recommends msitools openssl wixl
WORKDIR /src
COPY Cargo.toml ./
COPY crates/sentinel-agent/package/ crates/sentinel-agent/package/
COPY scripts/package-agent-windows.sh scripts/
COPY --from=agent /src/target/x86_64-pc-windows-gnu/release/sentinel-agent.exe /built/
RUN ./scripts/package-agent-windows.sh /built/sentinel-agent.exe /out/agent

# Its checksum goes with those of the packages for Linux.
FROM agent AS packages
COPY --from=msi /out/agent /out/agent
RUN ./scripts/package-agent.sh amd64 target/x86_64-unknown-linux-musl/release/sentinel-agent /out/agent \
 && ./scripts/package-agent.sh arm64 target/aarch64-unknown-linux-musl/release/sentinel-agent /out/agent \
 && mkdir linux-amd64 linux-arm64 windows-amd64 \
 && cp target/x86_64-unknown-linux-musl/release/sentinel-agent linux-amd64/ \
 && cp target/aarch64-unknown-linux-musl/release/sentinel-agent linux-arm64/ \
 && cp target/x86_64-pc-windows-gnu/release/sentinel-agent.exe windows-amd64/ \
 && sha256sum linux-*/* windows-*/* > /out/agent/programs.txt

# Signs them. The keys are only here while this step runs; without them the
# agents of this image do not update themselves.
FROM msi AS release
COPY --from=packages /out/agent /release/agent
COPY scripts/sign-agent-release.sh scripts/
ARG RELEASE=0
RUN --mount=type=secret,id=agent_release_key --mount=type=secret,id=agent_release_key_next \
    ./scripts/sign-agent-release.sh /release/agent "$RELEASE" $(find /run/secrets -type f 2>/dev/null | sort)

# --- PostgreSQL's pg_dump and pg_restore, for backups, with the libraries
# they need. The C library is the runtime's: both are Debian 12.
FROM ${PG_IMAGE} AS pg
RUN mkdir -p /out/bin /out/lib \
 && cp /usr/lib/postgresql/16/bin/pg_dump /usr/lib/postgresql/16/bin/pg_restore /out/bin/ \
 && ldd /out/bin/pg_dump /out/bin/pg_restore | awk '$2 == "=>" { print $3 }' | sort -u \
    | grep -Ev '/lib(c|m|resolv)\.so' | xargs -I{} cp -L {} /out/lib/

# --- Runtime ---
FROM ${RUNTIME_IMAGE}
LABEL org.opencontainers.image.title="Sentinel" \
      org.opencontainers.image.description="Self-hosted network and server monitoring" \
      org.opencontainers.image.source="https://github.com/Stevy2191/Sentinel" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
# Also as `sentinel`, the name people type.
COPY --from=server /out/bin/ /usr/bin/
COPY --from=web /src/web/dist /usr/share/sentinel/web
# /install.sh and the agent's packages.
COPY --from=release /release/agent /usr/share/sentinel/web/agent
# The secret key lives here; mount a volume on it and back it up.
COPY --from=server --chown=65532:65532 /out/secrets /var/lib/sentinel/secrets
# Backups go here; mount a volume on it too.
COPY --from=server --chown=65532:65532 /out/backups /var/lib/sentinel/backups
COPY --from=pg /out /usr/lib/sentinel/pg
ENV SENTINEL_LISTEN=0.0.0.0:3101 \
    SENTINEL_WEB_DIR=/usr/share/sentinel/web \
    SENTINEL_SECRETS_DIR=/var/lib/sentinel/secrets \
    SENTINEL_BACKUP_DIR=/var/lib/sentinel/backups \
    SENTINEL_PG_DIR=/usr/lib/sentinel/pg
USER 65532:65532
EXPOSE 3101
HEALTHCHECK --interval=30s --timeout=10s --start-period=120s --retries=3 \
  CMD ["/usr/bin/sentinel-server", "healthcheck"]
ENTRYPOINT ["/usr/bin/sentinel-server"]
# Which build this is, for System health. Last, so that nothing is built again for it.
ARG BUILD=
ENV SENTINEL_BUILD=${BUILD}
