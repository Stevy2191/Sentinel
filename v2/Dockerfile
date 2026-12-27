# Sentinel 2 server image: the server binary and the built web interface,
# on a distroless base, running as a non-root user. Build from v2/:
#   docker build -t sentinel:dev .
# Deploy with deploy/compose.yaml; see help/install-with-docker-compose.md.

# Pinned base images (update together, after the CI build passes).
ARG RUST_IMAGE=rust:1.100-slim-bookworm
ARG NODE_IMAGE=node:22.21-alpine3.22
ARG PG_IMAGE=postgres:16.16-bookworm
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
COPY spikes/ spikes/
RUN cargo build --release --locked -p sentinel-server \
 && mkdir -p /out/secrets /out/backups \
 && mkdir -p /out/bin \
 && cp target/release/sentinel-server /out/bin/ \
 && ln -s sentinel-server /out/bin/sentinel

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
