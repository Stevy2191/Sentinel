#!/usr/bin/env bash
# Runs the Sentinel 2 tests, including database integration tests, against a
# throwaway TimescaleDB container that is removed afterwards.
#
#   ./scripts/test-db.sh                  # cargo test --locked (whole workspace)
#   ./scripts/test-db.sh -p sentinel-store migrations -- --nocapture
#   ./scripts/test-db.sh --prepare        # refresh .sqlx/ after changing a query
#
# Needs Docker. --prepare also needs sqlx-cli:
#   cargo install sqlx-cli --version 0.9.1 --no-default-features --features postgres,rustls --locked
set -euo pipefail
cd "$(dirname "$0")/.."

image="timescale/timescaledb:2.30.1-pg16"
name="sentinel2-testdb-$$"
docker run -d --rm --name "$name" \
  -e POSTGRES_USER=sentinel -e POSTGRES_PASSWORD=test -e POSTGRES_DB=sentinel \
  -p 127.0.0.1::5432 \
  "$image" \
  postgres -c shared_preload_libraries=timescaledb -c timescaledb.telemetry_level=off \
  -c timescaledb.max_background_workers=100 -c max_worker_processes=130 \
  >/dev/null
trap 'docker stop "$name" >/dev/null 2>&1 || true' EXIT

# The image runs a temporary postgres for initdb, then restarts into the real
# one; both answer pg_isready, so wait for "ready to accept connections" to
# appear twice in the log (temporary, then real) before trusting a query.
for _ in $(seq 1 120); do
  count="$(docker logs "$name" 2>&1 | grep -c 'database system is ready to accept connections' || true)"
  if [ "${count:-0}" -ge 2 ]; then break; fi
  sleep 0.5
done
for _ in $(seq 1 60); do
  if docker exec "$name" psql -U sentinel -d sentinel -Atc 'select 1' >/dev/null 2>&1; then break; fi
  sleep 0.5
done

port="$(docker port "$name" 5432/tcp | head -1 | awk -F: '{print $NF}')"
url="postgres://sentinel:test@127.0.0.1:${port}/sentinel?sslmode=disable"

if [ "${1:-}" = "--prepare" ]; then
  # Query macros are checked against a migrated database, then cached in
  # .sqlx/ so builds (and CI) work without one.
  DATABASE_URL="$url" sqlx migrate run --source migrations
  DATABASE_URL="$url" cargo sqlx prepare --workspace -- --all-targets
  exit 0
fi

export SENTINEL_TEST_DATABASE_URL="$url"
# Fail instead of skipping when a database test cannot reach the database.
export SENTINEL_TEST_REQUIRE_DB=1
cargo test --locked "$@"
