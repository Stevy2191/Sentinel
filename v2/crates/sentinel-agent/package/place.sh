#!/bin/sh
# Puts the agent in its place where neither .deb nor .rpm can: install.sh and
# the updater run it from the unpacked .tar.gz.
set -e
cd "$(dirname "$0")"
sh ./before-install.sh
# A running program cannot be written to, only replaced.
install -m 0755 sentinel-agent /usr/bin/sentinel-agent.new
mv /usr/bin/sentinel-agent.new /usr/bin/sentinel-agent
install -D -m 0755 which-machine.sh /usr/libexec/sentinel-agent/which-machine
for unit in sentinel-agent.service sentinel-agent-update.service sentinel-agent-update.path; do
  install -D -m 0644 "$unit" "/etc/systemd/system/$unit"
done
install -D -m 0644 sysusers.conf /etc/sysusers.d/sentinel-agent.conf
sh ./after-install.sh
