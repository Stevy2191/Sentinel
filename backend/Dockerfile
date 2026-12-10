# Build stage. Go version must satisfy go.mod (go 1.25).
FROM golang:1.26-alpine AS builder

# Module source and network behaviour, overridable at build time:
#   --build-arg GOPROXY=https://your-mirror/,direct
#   --build-arg GOPROXY=off            (fully offline, needs a vendor/ dir)
# GOPRIVATE/GONOSUMDB are not needed here: every dependency is public.
#
# goproxy.cn is listed first because Google's CDN times out from some regions.
# The chain falls through to proxy.golang.org and then a direct fetch, so the
# ordering is a latency preference rather than a dependency on any one mirror.
#
# Note this is set as an ENV, not via `go env -w`: an OS environment variable
# takes precedence over the go env config file, and `go env -w` in a later RUN
# would be silently ignored here - Go itself warns
# "does not override conflicting OS environment variable".
ARG GOPROXY=https://goproxy.cn,https://proxy.golang.org,direct
ARG GOSUMDB=sum.golang.org
ENV GOPROXY=${GOPROXY}     GOSUMDB=${GOSUMDB}     GOFLAGS=-mod=mod

# Stamped into the binaries below. "dev" for a local `docker compose build`;
# CI passes the real released version (docker-build.yml derives both from the
# same git tag that becomes the image's own Docker tag, so a binary's
# self-reported version always matches the image it shipped in).
#
# AGENT_VERSION previously had no matching ARG declaration, so the
# `${AGENT_VERSION:-1.0.0}` below was dead: the shell variable was never set,
# and the fallback silently won every time regardless of what was passed in.
ARG SENTINEL_VERSION=dev
ARG AGENT_VERSION=1.1.0

WORKDIR /app
COPY go.mod go.sum ./
# Cache mounts keep the module and build caches across image builds, so a code
# change no longer re-downloads every dependency.
RUN --mount=type=cache,target=/go/pkg/mod     go mod download

COPY . .
# Static binary (pure-Go pgx driver) so it runs on a minimal alpine image.
# -trimpath drops absolute build paths; -s -w strips the symbol table.
RUN --mount=type=cache,target=/go/pkg/mod     --mount=type=cache,target=/root/.cache/go-build     CGO_ENABLED=0 go build -trimpath -ldflags="-s -w -X main.version=${SENTINEL_VERSION}" -o sentinel ./cmd/sentinel

# The monitoring agent, cross-built for the architectures a host is likely to
# be. Built here so the server can hand the binary to an installer rather than
# depending on a release host being reachable from the monitored machine.
#
# Windows is amd64 only: that covers Windows Server 2016+ and Windows 10/11,
# which is the entire target for the Windows install path today.
RUN --mount=type=cache,target=/go/pkg/mod \
    --mount=type=cache,target=/root/.cache/go-build \
    mkdir -p /app/agent-dist && \
    for arch in amd64 arm64; do \
      CGO_ENABLED=0 GOOS=linux GOARCH=$arch go build -trimpath \
        -ldflags="-s -w -X main.version=${AGENT_VERSION:-1.1.0}" \
        -o /app/agent-dist/sentinel-agent-linux-$arch ./cmd/agent; \
    done && \
    CGO_ENABLED=0 GOOS=windows GOARCH=amd64 go build -trimpath \
      -ldflags="-s -w -X main.version=${AGENT_VERSION:-1.1.0}" \
      -o /app/agent-dist/sentinel-agent-windows-amd64.exe ./cmd/agent

# Runtime stage.
# Alpine is pinned: alpine:latest (3.25) no longer ships postgresql16-client.
FROM alpine:3.24
# curl is used by the docker-compose healthcheck; tzdata for time zones.
#
# postgresql16-client supplies pg_dump and psql for database backup and
# restore. The major version is pinned to the server's rather than tracking
# "latest": pg_dump refuses to dump a server newer than itself, and a client
# ahead of the server writes archives the server cannot read back. Change this
# in step with the postgres image in docker-compose.
RUN apk --no-cache add ca-certificates tzdata curl postgresql16-client
WORKDIR /app
COPY --from=builder /app/sentinel .
COPY migrations/ ./migrations/
COPY --from=builder /app/agent-dist/ ./agent-dist/
# Generated report PDFs land here. Mount it as a volume in compose, or reports
# are lost whenever the container is replaced.
#
# No PDF engine is installed on purpose: reports are drawn in pure Go
# (services/pdf_renderer.go). wkhtmltopdf, the usual choice, has no Alpine
# package and was archived upstream in 2023 with open CVEs.
RUN mkdir -p /app/reports && chmod 755 /app/reports
VOLUME ["/app/reports"]
EXPOSE 3001
CMD ["./sentinel"]
