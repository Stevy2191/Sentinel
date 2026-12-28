#!/usr/bin/env bash
# Writes which files belong to this release of the agent, and signs that list:
#   ./scripts/sign-agent-release.sh out/agent 1798417027 release-key.pem
# The number has to go up with every release. Without a key, or with an empty
# one, the list is not signed, and no agent updates itself to it.
# New key: openssl genpkey -algorithm ed25519. See docs/dev/agent.md.
set -euo pipefail
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../Cargo.toml")"
folder="$1"
number="$2"
shift 2
keys=()
for key in "$@"; do keys+=("$(realpath "$key")"); done
cd "$folder"
[[ "$number" =~ ^[0-9]+$ ]] || { echo "Not a number: $number" >&2; exit 1; }
{
  printf 'Sentinel agent release 1\nnumber %s\nversion %s\n' "$number" "$version"
  # Of the packages, and of the programs in them.
  cat sha256.txt programs.txt
} > release.txt
rm -f release.sig
for key in "${keys[@]}"; do
  [ -s "$key" ] || continue
  openssl pkeyutl -sign -rawin -inkey "$key" -in release.txt | base64 -w0 >> release.sig
  echo >> release.sig
done
[ -e release.sig ] || echo "No key: this release of the agent is not signed." >&2
