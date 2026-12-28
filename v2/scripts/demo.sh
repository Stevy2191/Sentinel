#!/usr/bin/env bash
# Runs Sentinel with a throwaway demo database: made-up hosts, no real
# checks (SENTINEL_CHECKS=off), no passwords looked up online. For the browser
# tests, screenshots and looking around. Everything is removed when it stops
# (Ctrl C).
#
#   ./scripts/demo.sh             # build, start on http://127.0.0.1:3199, add demo data
#   ./scripts/demo.sh --no-seed   # an empty server (the browser tests seed it themselves)
#
# Needs Docker, unless SENTINEL_DEMO_DATABASE_URL points at an EMPTY
# TimescaleDB database. SENTINEL_DEMO_PORT and SENTINEL_DEMO_STATE (a folder
# name in web/e2e) let a second one run beside it. Needs Node 22.18 or newer for the demo data.
set -euo pipefail
cd "$(dirname "$0")/.."

port="${SENTINEL_DEMO_PORT:-3199}"
state="$PWD/web/e2e/${SENTINEL_DEMO_STATE:-.state}"
rm -rf "$state"
mkdir -p "$state/secrets"
container=""
server=""
cleanup() {
  # `|| true`: a stopped server's exit code would end the script here.
  [ -n "$server" ] && { kill "$server" && wait "$server"; } 2>/dev/null || true
  [ -n "$container" ] && docker stop "$container" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 0' INT TERM

[ -f web/dist/index.html ] || { echo "Build the web app first: cd web && npm ci && npm run build" >&2; exit 1; }
cargo build --locked -p sentinel-server -p sentinel-simdevice

url="${SENTINEL_DEMO_DATABASE_URL:-}"
if [ -z "$url" ]; then
  container="sentinel2-demo-$$"
  docker run -d --rm --name "$container" \
    -e POSTGRES_USER=sentinel -e POSTGRES_PASSWORD=demo -e POSTGRES_DB=sentinel \
    -p 127.0.0.1::5432 timescale/timescaledb:2.30.1-pg16 >/dev/null
  # The image starts a temporary server first; wait for the real one.
  for _ in $(seq 1 120); do
    n="$(docker logs "$container" 2>&1 | grep -c 'database system is ready to accept connections' || true)"
    [ "${n:-0}" -ge 2 ] && break
    sleep 0.5
  done
  url="postgres://sentinel:demo@127.0.0.1:$(docker port "$container" 5432/tcp | head -1 | awk -F: '{print $NF}')/sentinel?sslmode=disable"
fi

# How the demo data's states get in (web/e2e/seed.ts): no check ever runs here.
if [ -n "$container" ]; then
  sql="docker exec -i $container psql -U sentinel -d sentinel"
else
  sql="psql $(printf %q "$url")"
fi
printf '#!/bin/sh\nexec %s -qv ON_ERROR_STOP=1\n' "$sql" >"$state/psql"
chmod 700 "$state/psql"

NO_COLOR=1 SENTINEL_DATABASE_URL="$url" SENTINEL_LISTEN="127.0.0.1:$port" SENTINEL_CHECKS=off \
  SENTINEL_BREACHED_PASSWORD_CHECK_ONLINE=false \
  SENTINEL_SECRETS_DIR="$state/secrets" SENTINEL_BACKUP_DIR="$state/backups" SENTINEL_WEB_DIR="$PWD/web/dist" \
  "${CARGO_TARGET_DIR:-target}/debug/sentinel-server" >"$state/server.log" 2>&1 &
server=$!
for _ in $(seq 1 120); do
  curl -fsS --noproxy '*' "http://127.0.0.1:$port/health" >/dev/null 2>&1 && break
  kill -0 "$server" 2>/dev/null || { cat "$state/server.log" >&2; exit 1; }
  sleep 0.5
done

if [ "${1:-}" != "--no-seed" ]; then
  SENTINEL_DEMO_PORT="$port" node web/e2e/seed.ts
fi
echo "Demo running on http://127.0.0.1:$port (log: $state/server.log). Ctrl C stops and removes it."
wait "$server"
