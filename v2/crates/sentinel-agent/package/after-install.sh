#!/bin/sh
# After the package was installed or updated, on Debian and Red Hat alike.
# install.sh runs it too where there is no package.
set -e
state=/var/lib/sentinel-agent
systemd-sysusers sentinel-agent.conf
if [ ! -d "$state" ]; then
  install -d -m 0700 -o sentinel-agent -g sentinel-agent "$state"
fi
# From before which-machine.sh looked at each start.
rm -f "$state/machine-uuid"
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload
  # Not where an administrator masked it.
  systemctl enable --quiet --now sentinel-agent-update.path 2> /dev/null || true
  # An update: the new program takes over.
  systemctl try-restart sentinel-agent.service
fi
