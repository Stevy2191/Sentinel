#!/usr/bin/env bash
# Checks a release build of the agent: it starts, is no larger than 12 MB, and
# needs no libraries that a server may not have. Runs in CI for every system.
#   ./scripts/check-agent.sh target/x86_64-unknown-linux-musl/release/sentinel-agent
set -euo pipefail
program="$1"
limit=$((12 * 1000 * 1000))

"$program"

size="$(wc -c < "$program")"
echo "size: $size bytes of $limit"
[ "$size" -le "$limit" ] || { echo "The agent is larger than 12 MB." >&2; exit 1; }

case "$program" in
  *.exe)
    # The C runtime must be inside the program. A program that needs it names
    # its file; Windows itself brings all others.
    if grep -aiqE 'vcruntime[0-9_]*\.dll|api-ms-win-crt-[a-z0-9-]*\.dll' "$program"; then
      echo "The agent needs the Visual C++ runtime installed." >&2
      exit 1
    fi
    ;;
  *)
    headers="$(LC_ALL=C readelf --program-headers --dynamic "$program")"
    if grep -E 'INTERP|\(NEEDED\)' <<< "$headers"; then
      echo "The agent needs libraries of the system." >&2
      exit 1
    fi
    ;;
esac
echo "needs no libraries"
