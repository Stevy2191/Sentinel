#!/usr/bin/env bash
# Three signed releases of the agent for scripts/try-agent.ts, made from one
# program: `base` as it is, `good`, which is another file that works, and `bad`,
# which ends at once.
#   ./scripts/try-releases.sh target/x86_64-unknown-linux-musl/release/sentinel-agent OUT
# Needs nfpm and openssl.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
program="$1"
mkdir -p "$2"
out="$(realpath "$2")"
openssl genpkey -algorithm ed25519 -out "$out/key.pem"
openssl pkey -in "$out/key.pem" -pubout -outform DER | tail -c 32 | base64 | tr '+/' '-_' | tr -d '=' > "$out/key.pub"
number=0
for release in base good bad; do
  number=$((number + 1))
  made="$out/$release-program/linux-amd64"
  mkdir -p "$made"
  case "$release" in
    base) cp "$program" "$made/sentinel-agent" ;;
    # What comes after the program itself does not matter to Linux.
    good) { cat "$program"; echo good; } > "$made/sentinel-agent" ;;
    bad) printf '#!/bin/sh\nexit 1\n' > "$made/sentinel-agent" ;;
  esac
  chmod 755 "$made/sentinel-agent"
  "$here/package-agent.sh" amd64 "$made/sentinel-agent" "$out/$release"
  (cd "$out/$release-program" && sha256sum linux-amd64/sentinel-agent) > "$out/$release/programs.txt"
  "$here/sign-agent-release.sh" "$out/$release" "$number" "$out/key.pem"
done
