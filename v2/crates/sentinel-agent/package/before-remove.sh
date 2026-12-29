#!/bin/sh
# Not when an update replaces the package: "upgrade" on Debian, 1 on Red Hat.
case "$1" in
  remove | 0)
    if [ -d /run/systemd/system ]; then
      systemctl disable --now sentinel-agent-update.path sentinel-agent-packages.timer sentinel-agent-disks.timer sentinel-agent.service || true
    fi
    ;;
esac
