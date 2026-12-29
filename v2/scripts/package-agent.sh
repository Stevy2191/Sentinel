#!/usr/bin/env bash
# Makes the packages of the agent for Linux from a program that is built:
#   ./scripts/package-agent.sh amd64 target/x86_64-unknown-linux-musl/release/sentinel-agent out
# Needs nfpm (https://nfpm.goreleaser.com). The Dockerfile runs it, and puts
# what it makes where /install.sh looks for it.
set -euo pipefail
arch="$1"
program="$(realpath "$2")"
mkdir -p "$3"
out="$(realpath "$3")"
cd "$(dirname "$0")/.."
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
cd crates/sentinel-agent/package
for kind in deb rpm; do
  ARCH="$arch" VERSION="$version" PROGRAM="$program" \
    nfpm package --config nfpm.yaml --packager "$kind" --target "$out/sentinel-agent_$arch.$kind"
done
# For systems with neither.
tar -czf "$out/sentinel-agent_$arch.tar.gz" --owner=0 --group=0 \
  sentinel-agent.service sentinel-agent-update.service sentinel-agent-update.path sysusers.conf which-machine.sh \
  sentinel-agent-packages.service sentinel-agent-packages.timer \
  sentinel-agent-disks.service sentinel-agent-disks.timer \
  before-install.sh after-install.sh place.sh -C "$(dirname "$program")" sentinel-agent
(cd "$out" && sha256sum sentinel-agent_* > sha256.txt)
