#!/bin/sh
# The key and the settings stay, so that the same host comes back when it is
# installed again. Debian removes them with "purge".
case "$1" in
  purge) rm -rf /var/lib/sentinel-agent /var/lib/sentinel-agent-update /var/lib/sentinel-agent-packages /var/lib/sentinel-agent-disks /etc/sentinel-agent ;;
esac
if [ -d /run/systemd/system ]; then
  systemctl daemon-reload || true
fi
