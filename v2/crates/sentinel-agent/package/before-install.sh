#!/bin/sh
# Before the package is installed or updated, on Debian and Red Hat alike.
# install.sh runs it too where there is no package.
#
# The agent of Sentinel 1 has the same names, in places that win over ours:
# its program would run instead of this one. It gets another name, and goes on.
set -e
units=/etc/systemd/system
program=/usr/local/bin/sentinel-agent
moved=sentinel-v1-agent
if grep -qsx "ExecStart=$program" "$units/sentinel-agent.service"; then
  runs="$(systemctl is-active sentinel-agent.service || true)"
  # First its copy, so that nothing is lost when this stops halfway.
  sed "s#^ExecStart=.*#ExecStart=/usr/local/bin/$moved#" "$units/sentinel-agent.service" > "$units/$moved.service"
  systemctl disable --now sentinel-agent.service
  if [ -e "$program" ]; then mv -f "$program" "/usr/local/bin/$moved"; fi
  rm "$units/sentinel-agent.service"
  systemctl daemon-reload
  if [ "$runs" = active ]; then systemctl enable --now "$moved.service"; fi
fi
