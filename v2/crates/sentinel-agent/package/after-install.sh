#!/bin/sh
# After the package was installed or updated, on Debian and Red Hat alike.
# install.sh runs it too where there is no package.
set -e
state=/var/lib/sentinel-agent
systemd-sysusers sentinel-agent.conf
if [ ! -d "$state" ]; then
  install -d -m 0700 -o sentinel-agent -g sentinel-agent "$state"
fi
# Only root may read which machine this is, and the agent is not root. In a
# container it is the number of the server below, which is another host.
if systemd-detect-virt --quiet --container; then
  rm -f "$state/machine-uuid"
elif [ -r /sys/class/dmi/id/product_uuid ]; then
  (umask 077 && cat /sys/class/dmi/id/product_uuid > "$state/machine-uuid")
  chown sentinel-agent:sentinel-agent "$state/machine-uuid"
fi
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload
  # An update: the new program takes over.
  systemctl try-restart sentinel-agent.service
fi
