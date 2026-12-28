#!/usr/bin/env bash
# Makes the agent's installer for Windows, on Linux, from a program that is built:
#   ./scripts/package-agent-windows.sh target/x86_64-pc-windows-gnu/release/sentinel-agent.exe out
# Needs wixl, msibuild and msiinfo (Debian: wixl, msitools). The Dockerfile runs
# it before package-agent.sh, which writes the checksums of both.
set -euo pipefail
program="$(realpath "$1")"
mkdir -p "$2"
msi="$(realpath "$2")/sentinel-agent_amd64.msi"
cd "$(dirname "$0")/.."
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
rm -f "$msi"
wixl -a x64 -D "Version=$version" -D "Program=$program" -o "$msi" crates/sentinel-agent/package/windows.wxs

# What wixl leaves out without a word.
upgrade="$(msiinfo export "$msi" Property | tr -d '\r' | sed -n 's/^UpgradeCode\t//p')"
# Replaces whatever agent is there: older, newer, or another build of the same version.
# 257: from 0.0.0 on, and its settings stay.
# 11282 is 3090 (a program that was installed, run by the system while installing)
# and 8192: its command, with the token, stays out of the log.
msibuild "$msi" \
  -q "DELETE FROM \`Upgrade\` WHERE \`ActionProperty\` = 'WIX_UPGRADE_DETECTED'" \
  -q "DELETE FROM \`Upgrade\` WHERE \`ActionProperty\` = 'WIX_DOWNGRADE_DETECTED'" \
  -q "INSERT INTO \`Upgrade\` (\`UpgradeCode\`, \`VersionMin\`, \`VersionMax\`, \`Language\`, \`Attributes\`, \`Remove\`, \`ActionProperty\`) VALUES ('$upgrade', '0.0.0', '', '', 257, '', 'WIX_UPGRADE_DETECTED')" \
  -q "UPDATE \`Property\` SET \`Value\` = 'SERVER;TOKEN;PROXY;WIX_UPGRADE_DETECTED' WHERE \`Property\` = 'SecureCustomProperties'" \
  -q "INSERT INTO \`Property\` (\`Property\`, \`Value\`) VALUES ('MsiHiddenProperties', 'TOKEN')" \
  -q "UPDATE \`CustomAction\` SET \`Type\` = 11282 WHERE \`Action\` = 'Setup'" \
  -q "UPDATE \`InstallExecuteSequence\` SET \`Sequence\` = 1501 WHERE \`Action\` = 'RemoveExistingProducts'"

# Without these the token would stand in a log that anyone may read, so look.
has() {
  msiinfo export "$msi" "$1" | tr -d '\r' | grep -E "$2" > /dev/null || { echo "The installer lacks $1: $2" >&2; exit 1; }
}
has Property '^MsiHiddenProperties	TOKEN$'
has Property '^SecureCustomProperties	SERVER;TOKEN;PROXY;WIX_UPGRADE_DETECTED$'
has CustomAction '^Setup	11282	'
has CustomAction '^Rights	3090	'
has Upgrade '	0\.0\.0			257		WIX_UPGRADE_DETECTED$'
[ "$(msiinfo export "$msi" Upgrade | grep -c WIX_)" = 1 ] || { echo "The installer has another row in Upgrade" >&2; exit 1; }
has InstallExecuteSequence '^RemoveExistingProducts		1501$'
has ServiceInstall '	SentinelAgentUpdate	'
has ServiceInstall '	NT SERVICE\\SentinelAgent	'
